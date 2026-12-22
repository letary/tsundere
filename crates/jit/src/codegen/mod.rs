//! Code generation: a [`Plan`] into Cranelift IR, one Cranelift block per plan block.
//!
//! `Gen` is one type in several files: this one has its state, the frame's rules, the registers,
//! control flow, the exits and the instruction loop; `props.rs` named properties and fields,
//! `elems.rs` elements of arrays and typed arrays, `alloc.rs` allocation, `arith.rs` arithmetic,
//! comparisons and intrinsics, `calls.rs` calls and returns.
//!
//! Each register has one Cranelift variable per representation (`vi`, `vf`, `vb`); `reps` is the
//! representation of every register at the instruction being generated, and follows
//! [`plan::step`] exactly (checked after every instruction and on every edge).
//!
//! # The frame
//!
//! A store to a register's slot has the frame's `set` semantics: the value it replaces is
//! released if it is a heap value. A value that may be a heap value is stored with its own count
//! when it is made or read (`write_through`); a compiled register (`Int`, `Float`, `Boxed`) holds
//! no heap value, so storing it (`spill`) takes no count. So the stores before an exit, a step or
//! a call need no ordering: none of them takes a count another one could depend on.
//!
//! # Uncounted values
//!
//! A `Borrowed` register (plan, "Uncounted values") holds a value with no count, alive only while
//! nothing is released. Three places keep the rule, and no instruction's code has to:
//!
//! - `ins` keeps every such register (`settle`: counted, stored, `Loaded`) before an instruction
//!   that does not run with them (`Ins::keeps`);
//! - `call_fn` keeps them (`keep_all`: counted and stored, still `Borrowed`) before every call of
//!   a function of the VM not listed in `releases_nothing`: every release compiled code makes
//!   (`release_if_heap`), every slow path, every step is such a call, so a function that is not
//!   listed costs speed, never soundness;
//! - `exit` keeps them before it stores the registers.
//!
//! An edge keeps nothing: at a join an uncounted register stays one, and every other
//! representation becomes one for free (`coerce`). The values are counted before any store
//! (`vmj::keep_regs`): what a store releases may be what held another of them; a register whose
//! slot already holds its value is left as it is (its count is there). The run's loop forgets the
//! dead ones before each instruction (`drop_dead`): after a release their variables may dangle.
//! The return block runs with none (`fill_ret_block`): a result got its count where it was made.
//!
//! # Exits
//!
//! An exit before instruction `pc` stores every compiled register and returns `pc`. A return is
//! made here (`ret_done`, `JIT_DONE`): the result replaces the callee, and the registers compiled
//! code may have left a heap value in are released, so no loop over the whole frame runs (a large
//! typed function's registers are mostly doubles it never stores); a function with a rest
//! parameter, a generator, an async function, stores only the result and leaves the return to
//! `op_ret`. An exit for an exception
//! (`JIT_THROW`) stores nothing when no handler of the function covers `pc`: the unwinder then
//! only releases the frame, and a compiled register holds nothing to release.
//!
//! # Calls into the VM
//!
//! The VM's functions are called as symbols of the module, which resolves each to the function's
//! address (`call_fn`), with the platform's C calling convention (`extern "C"` on both sides): the
//! code is the same on every target Cranelift has.
//!
//! # Calls of compiled code
//!
//! A `Call`, `CallM` or `CallT` enters its callee's compiled code from here when the site's guard
//! holds, on a frame built above this function's registers (`call_up`, `direct`), and calls
//! through the VM otherwise. docs/jit.md, "Calls", has the protocol.
//!
//! # Calls of host functions
//!
//! A `Call` or `CallM` whose callee is a host function with a fast entry (`host::FastCall`: the
//! arguments as the VM holds them, one shape for every signature) calls the entry from here, on
//! the window the bytecode has (`host_call`), where it would call through the VM: the callee's
//! own `HostFn` is the guard (two loads past the kind test), so no site learns anything.
//! docs/native-calls.md has the protocol.

use crate::plan::{self, AOp, Cc, Class, Direct, Effects, FOp, Ins, Intrinsic, Jcc, Kind, MathFn, NativeCall, Plan, Pooled, Rep, Rhs, State, WOp};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::types::{F32, F64, I8, I16, I32, I64};
use cranelift_codegen::ir::{self, AbiParam, Block, InstBuilder, MemFlagsData, Signature, StackSlotData, StackSlotKind};
use cranelift_codegen::isa::{CallConv, TargetFrontendConfig};
use cranelift_module::Module;
use cranelift_frontend::{FunctionBuilder, Variable};
use std::collections::HashMap;
use tsundere_core::Value;
use tsundere_core::interp::jit::{self as vmj, Elem, kinds, layout};
use tsundere_core::interp::{TYPEOF_BIGINT, TYPEOF_BOOLEAN, TYPEOF_FUNCTION, TYPEOF_NUMBER, TYPEOF_OBJECT, TYPEOF_STRING, TYPEOF_SYMBOL, TYPEOF_UNDEFINED};
use tsundere_core::object::{JIT_DONE, JIT_THROW};
use tsundere_core::opcode::{self, Op};
use tsundere_core::value::{DEFAULT_NAN, HEAP_FIRST, HEAP_SPAN, INT_BASE, PTR_MASK};
use tsundere_core::vm::{Proto, Ty};

mod alloc;
mod arith;
mod calls;
mod elems;
mod inline;
mod props;
mod scalar;

/// The crate's own slow paths (lib.rs), by address.
#[derive(Clone, Copy)]
pub struct Fns {
    pub fmod: usize,
    pub to_int32: usize,
    pub mul_wrap: usize,
    /// `Math.sin` / `Math.cos` as the builtins compute them (`libm`'s).
    pub sin: usize,
    pub cos: usize,
}

/// The test mode that forces exits and slow paths (`TSUN_DERE_FUEL`): the process-wide counter
/// of instruction boundaries and the value it restarts from, and the counter of guards, every
/// third of which takes its slow path.
#[derive(Clone, Copy)]
pub struct Fuel {
    pub counter: *mut i64,
    pub reset: i64,
    pub guards: *mut i64,
}

/// What `step` returns for an edge whose state differs from the fall-through's.
type Edges = (State, Option<State>);

/// What compiled code found at its entry of a register that holds the same value throughout
/// (`Plan::invariant`): whether it is a typed array (an `i8`), and then its element type, its data
/// and its length, which never change while it lives.
#[derive(Clone, Copy)]
struct TypedFact {
    ok: ir::Value,
    elem: ir::Value,
    data: ir::Value,
    len: ir::Value,
}

/// A typed array's element as compiled code loaded it: an int32 or a double.
#[derive(Clone, Copy)]
enum Elt {
    I(ir::Value),
    F(ir::Value),
}

pub struct Gen<'a> {
    b: FunctionBuilder<'a>,
    p: &'a Proto,
    plan: &'a Plan,
    fns: Fns,
    fuel: Option<Fuel>,
    call_conv: CallConv,
    vi: Vec<Variable>,
    vf: Vec<Variable>,
    vb: Vec<Variable>,
    reps: Vec<Rep>,
    /// Whether every path, and whether some path, to here wrote each register (`State::init`,
    /// `State::some`), as the plan has them.
    init: Vec<bool>,
    some: Vec<bool>,
    /// The frame base (register 0) and the VM: the entry's parameters, which dominate everything.
    base: ir::Value,
    vm: ir::Value,
    entry: Block,
    blocks: Vec<Block>,
    /// The plan block being generated.
    cur: usize,
    /// The module, which declares the functions of the VM compiled code calls (`call_fn`), and
    /// those declarations in this function, by address and signature.
    module: &'a mut cranelift_jit::JITModule,
    imports: HashMap<(usize, Vec<ir::Type>, Option<ir::Type>), ir::FuncRef>,
    /// The module's slots (`GetMod`, `SetMod`).
    slots: *mut Value,
    /// The stack slot every store of many registers and every array literal gathers its values in
    /// (`spill_many`, `new_arr`): one per function, made when first needed, of `scratch_size`
    /// bytes (at most 16 bytes per register).
    scratch: Option<ir::StackSlot>,
    /// The array the last `GetNum` of a register read proved, in this plan block, with nothing
    /// that runs code since: the register, the length and the elements' block (a length of 0:
    /// none). `GetNum`s of one array in a row (a `Mat4`'s sixteen) test the index alone.
    num_cache: Option<(usize, ir::Value, ir::Value)>,
    /// The index in `plan.ins` of the instruction being generated.
    at: usize,
    /// The typed arrays of the registers `Plan::invariant` names, found at the entry.
    facts: Vec<Option<TypedFact>>,
    /// The one block every return made here goes to (`ret_done`), with the result and the index
    /// its return gives as parameters: made at the first return, filled in at the end.
    ret_block: Option<Block>,
    /// The calls compiled code may make itself (`call_up`): each one's `vmj::Site` (its cache, its
    /// arguments), in memory that lives as long as the code; by the call's pc.
    sites: HashMap<usize, *mut vmj::Site>,
    /// The groups of typed field accesses (`Plan::groups`): each one's `vmj::FieldGroup`, in memory
    /// that lives as long as the code.
    groups: Vec<*mut vmj::FieldGroup>,
    /// This function's own code, for a direct call of itself (a typed function's recursion).
    self_ref: Option<ir::FuncRef>,
    /// A measuring build's words of what compiled code does (`vmj::profile_jit`), and the
    /// instruction being compiled as the second holds it (its pc and opcode; 255 outside one).
    prof: Option<[usize; 2]>,
    cur_op: u64,
    /// The bits of the double constant a `Float` register holds, written in the plan block being
    /// generated (`bits`).
    konst: Vec<Option<u64>>,
    /// Set while the uncounted registers are being kept, or are known kept: `call_fn` then keeps
    /// nothing (see "Uncounted values").
    quiet: bool,
    /// The stack slot `keep_all` gathers its registers in: its own, since it runs inside
    /// `call_fn`, between a caller's stores into `scratch` and the call that reads them.
    kept: Option<ir::StackSlot>,
    /// `TSUN_DERE_BORROW=check`: every read of an uncounted register tests its value.
    check: bool,
    /// The word this code reads at its entry: 0, or the entry of the code the function was
    /// compiled to again, which it then calls (`run`).
    cell: *mut usize,
    /// In code made at the function's first call: the word that counts its entries down, and the
    /// JIT's function it calls at the last (`tier`), which compiles the function again.
    tier: Option<(*mut usize, usize)>,
    /// Where this code leaves because a guess failed (`guess_failed`): the instruction, and the
    /// instructions whose guess is given up with it.
    spec: Vec<(u32, Vec<u32>)>,
    /// The lists of registers the exits hand to `vmj::leave_regs`, each once (they live as long
    /// as the code): by their bytes.
    lists: HashMap<Vec<u8>, usize>,
    /// The block of the exit of a failed guess before an instruction, with the representations
    /// it was made for: every guard of the instruction that finds them the same jumps to it.
    guess_exits: HashMap<usize, (Block, Vec<Rep>)>,
    /// The function compiled, whatever body is being generated (`inline.rs`).
    root: &'a Proto,
    /// While a callee's body is generated inside its caller (`inline.rs`): where it leaves to, the
    /// closure it runs for, its site. `None` in the function's own code.
    inl: Option<inline::BodyCtx>,
    /// The guess an exit being made stands for, inside a body (`guess_failed`): its index in
    /// `vpcs` with `INLINE_PC`, which the caller counts (the JIT's `left`); 0 for any other exit.
    exit_gid: u32,
    /// The guesses inside bodies, each a site's path and a pc of the callee (`vpc`), by index:
    /// the earlier versions' first (`with_names`).
    vpcs: Vec<(Vec<u32>, u32)>,
    vpc_of: HashMap<(Vec<u32>, u32), u32>,
    /// The inlined sites, each its path and the functions it was compiled for, by the index its
    /// miss counter reports (the JIT's `inline_missed`): the earlier versions' first.
    inline_sites: Vec<(Vec<u32>, Vec<usize>)>,
    /// `mark`'s: the instruction (its opcode and 1; 0 outside any) and the part of its code.
    loc: u32,
    /// The block every way out of the function but its returns' block (`fill_ret_block`) jumps
    /// to, with what the function answers (`out`): the one place those leave from.
    out_block: Option<Block>,
    /// The registers of the frame being made that hold an instance not made (`scalar.rs`).
    virt: Vec<(usize, scalar::Virtual)>,
}

/// What generating a function gives besides its IR: where its code leaves because a guess failed
/// (`Gen::spec`), the guesses inside bodies (`Gen::vpcs`), the inlined sites (`Gen::inline_sites`).
pub struct Made {
    pub spec: Vec<(u32, Vec<u32>)>,
    pub vpcs: Vec<(Vec<u32>, u32)>,
    pub sites: Vec<(Vec<u32>, Vec<usize>)>,
}

/// The bit of a guess's index inside a body (`Gen::vpc`), where a pc of the function's own is.
pub const INLINE_PC: u32 = 1 << 31;

/// Frame slots and heap cells: aligned, and never a trap.
fn mem() -> MemFlagsData {
    MemFlagsData::trusted()
}

/// Words of the code (an inline cache: a pointer at a 4-byte boundary) and typed array data.
fn raw() -> MemFlagsData {
    MemFlagsData::new().with_notrap()
}

/// What `TSUN_DERE_COUNT` calls a call of `vmj::keep_regs`, by how many registers it keeps.
const KEPT: [&str; 4] = ["keep_regs of 1", "keep_regs of 2", "keep_regs of 3", "keep_regs of 4 or more"];

impl<'a> Gen<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(mut b: FunctionBuilder<'a>, p: &'a Proto, plan: &'a Plan, fns: Fns, fuel: Option<Fuel>, call_conv: CallConv, self_ref: Option<ir::FuncRef>, module: &'a mut cranelift_jit::JITModule, cell: *mut usize, tier: Option<(*mut usize, usize)>) -> Gen<'a> {
        let n = plan.entry.rep.len();
        let vi = (0..n).map(|_| b.declare_var(I32)).collect();
        let vf = (0..n).map(|_| b.declare_var(F64)).collect();
        let vb = (0..n).map(|_| b.declare_var(I64)).collect();
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        let base = b.block_params(entry)[0];
        let vm = b.block_params(entry)[1];
        let blocks = plan.starts.iter().map(|_| b.create_block()).collect();
        let reps = plan.entry.rep.clone();
        let init = plan.entry.init.clone();
        let some = plan.entry.some.clone();
        let slots = vmj::module_slots(p);
        let facts = vec![None; n];
        let sites = call_sites(p, plan);
        let groups = field_groups(plan);
        Gen {
            b,
            p,
            plan,
            fns,
            fuel,
            call_conv,
            vi,
            vf,
            vb,
            reps,
            init,
            some,
            base,
            vm,
            entry,
            blocks,
            cur: 0,
            module,
            imports: HashMap::new(),
            slots,
            scratch: None,
            num_cache: None,
            at: 0,
            facts,
            ret_block: None,
            sites,
            groups,
            self_ref,
            prof: vmj::profile_jit().map(|w| [w[0] as usize, w[1] as usize]),
            cur_op: 255,
            konst: vec![None; n],
            quiet: false,
            kept: None,
            check: plan::borrow() == plan::Borrow::Check,
            cell,
            tier,
            spec: Vec::new(),
            lists: HashMap::new(),
            guess_exits: HashMap::new(),
            root: p,
            inl: None,
            exit_gid: 0,
            vpcs: Vec::new(),
            vpc_of: HashMap::new(),
            inline_sites: Vec::new(),
            virt: Vec::new(),
            loc: 0,
            out_block: None,
        }
    }

    /// Leaves the function with the answer `r` (an instruction's index and its marks, or the
    /// answer of newer code this code went on to): a jump to the one block that returns it
    /// (`fill_out_block`). A `return` of its own at each exit is the frame taken down at each:
    /// the saved registers restored, 70 bytes in a function that uses five and two of the
    /// floating-point ones, where the jump and its constant are 10; a function has an exit a guess.
    fn out(&mut self, r: ir::Value) {
        let block = match self.out_block {
            Some(b) => b,
            None => {
                let b = self.b.create_block();
                self.b.set_cold_block(b);
                self.b.append_block_param(b, I32);
                self.out_block = Some(b);
                b
            }
        };
        self.b.ins().jump(block, &[r.into()]);
    }

    /// The block `out` jumps to, once everything that does is made.
    fn fill_out_block(&mut self) {
        let Some(block) = self.out_block else { return };
        self.b.switch_to_block(block);
        let r = self.b.block_params(block)[0];
        self.b.ins().return_(&[r]);
    }

    /// `TSUN_DERE_SIZES=1`: the code made from here on is `part` (`crate::PARTS`) of the
    /// instruction being made, until `unmark` of what this returns. The mark is the source
    /// location Cranelift carries to the machine code, whose bytes the report adds up by it.
    fn mark(&mut self, part: u32) -> u32 {
        let was = self.loc;
        if crate::sizes_on() {
            self.loc = (was & 0xff) | part << 8;
            self.b.set_srcloc(ir::SourceLoc::new(self.loc));
        }
        was
    }

    fn unmark(&mut self, was: u32) {
        if crate::sizes_on() {
            self.loc = was;
            self.b.set_srcloc(ir::SourceLoc::new(was));
        }
    }

    /// The names earlier versions of the function's code gave the guesses inside their bodies and
    /// their inlined sites (`Made`): this code's are added after them, so that an index any
    /// version's code reports names what it named for that code.
    pub fn with_names(mut self, vpcs: Vec<(Vec<u32>, u32)>, sites: Vec<(Vec<u32>, Vec<usize>)>) -> Gen<'a> {
        self.vpc_of = vpcs.iter().enumerate().map(|(k, key)| (key.clone(), INLINE_PC | k as u32)).collect();
        self.vpcs = vpcs;
        self.inline_sites = sites;
        self
    }

    /// Generates the function; what it returns is where its code leaves on a failed guess
    /// (`spec`), by instruction, and what its bodies hold (`Made`).
    pub fn run(mut self, config: TargetFrontendConfig) -> Made {
        self.b.switch_to_block(self.entry);
        self.mark(crate::PART_ENTRY);
        // The function was compiled again since (the JIT's `left`): this code is the old one,
        // which closures and call sites still hold; it goes on to the new one, on the same frame.
        {
            let at = self.k64(self.cell as u64);
            let newer = self.b.ins().load(I64, mem(), at, 0);
            let (fwd, cont) = (self.b.create_block(), self.b.create_block());
            self.b.set_cold_block(fwd);
            self.b.ins().brif(newer, fwd, &[], cont, &[]);
            self.b.switch_to_block(fwd);
            let mut sig = Signature::new(self.call_conv);
            sig.params.extend([AbiParam::new(I64), AbiParam::new(I64)]);
            sig.returns.push(AbiParam::new(I32));
            let sig = self.b.import_signature(sig);
            let (base, vm) = (self.base, self.vm);
            let call = self.b.ins().call_indirect(sig, newer, &[base, vm]);
            let r = self.b.inst_results(call)[0];
            self.out(r);
            self.b.switch_to_block(cont);
            // Code made at the first call: its entries counted down, and at the last the function
            // compiled again from what its sites saw (the JIT's `tier`); the new code takes this
            // call too.
            if let Some((count, tier)) = self.tier {
                let at = self.k64(count as u64);
                let n = self.b.ins().load(I64, mem(), at, 0);
                let n = self.b.ins().iadd_imm_s(n, -1);
                self.b.ins().store(mem(), n, at, 0);
                let (last, made, cont) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
                self.b.set_cold_block(last);
                self.b.set_cold_block(made);
                self.b.ins().brif(n, cont, &[], last, &[]);
                self.b.switch_to_block(last);
                let mut tsig = Signature::new(self.call_conv);
                tsig.params.push(AbiParam::new(I64));
                tsig.returns.push(AbiParam::new(I64));
                let tsig = self.b.import_signature(tsig);
                let (f, p) = (self.k64(tier as u64), self.k64(self.p as *const Proto as u64));
                let call = self.b.ins().call_indirect(tsig, f, &[p]);
                let newer = self.b.inst_results(call)[0];
                // Not compiled again (the JIT's `unchanged`): this code is entered once more, the
                // count set again. The call does not join the code below: a block that a call of
                // the VM may reach first is one where no load of the frame is known (Cranelift's
                // alias analysis), and every read of a parameter was then made again in the body.
                let again = match self.self_ref {
                    Some(own) => {
                        let again = self.b.create_block();
                        self.b.set_cold_block(again);
                        self.b.ins().brif(newer, made, &[], again, &[]);
                        self.b.switch_to_block(again);
                        let call = self.b.ins().call(own, &[base, vm]);
                        let r = self.b.inst_results(call)[0];
                        self.out(r);
                        true
                    }
                    None => false,
                };
                if !again {
                    self.b.ins().brif(newer, made, &[], cont, &[]);
                }
                self.b.switch_to_block(made);
                let call = self.b.ins().call_indirect(sig, newer, &[base, vm]);
                let r = self.b.inst_results(call)[0];
                self.out(r);
                self.b.switch_to_block(cont);
            }
        }
        self.prof_code();
        self.prof_put(1, 0);
        // With fuel, block 0 starts with a check that the entry skips: the counter counts the
        // boundaries between instructions compiled code executes.
        let start = if self.fuel.is_some() { self.b.create_block() } else { self.blocks[0] };
        // A typed function's typed parameters, read as their types (`plan::analyze`).
        for r in 0..self.reps.len() {
            match self.reps[r] {
                Rep::Float => {
                    let f = self.b.ins().load(F64, mem(), self.base, (8 * r) as i32);
                    self.b.def_var(self.vf[r], f);
                }
                // The low half of the word (little-endian: `layout`).
                Rep::Int => {
                    let x = self.b.ins().load(I32, mem(), self.base, (8 * r) as i32);
                    self.b.def_var(self.vi[r], x);
                }
                _ => {}
            }
        }
        // A function that may enter its callees' compiled code itself (`direct`) does so only
        // with room for it, tested once here: on the native stack (as `vmj::call` tests at each
        // of its calls), and on the register stack for a frame of any size above this one at each
        // of its calls. Else it does nothing (`JIT_LEAVE`): the interpreter runs it, and its
        // calls go through the interpreter's own, which use no native stack and put each frame
        // where the bytecode's window is (near the stack's end, where the stack-overflow
        // RangeError comes as without compiled code).
        // The frames of its inlined callees lie above its registers too, each with room for its
        // own direct calls (`room`).
        if !self.plan.direct.is_empty() {
            let sp = self.b.ins().get_stack_pointer(I64);
            let at = self.k64(vmj::stack_limit_at() as u64);
            let limit = self.b.ins().load(I64, mem(), at, 0);
            let limit = self.b.ins().iadd_imm_s(limit, vmj::STACK_RESERVE as i64);
            let low = self.b.ins().icmp(IntCC::UnsignedLessThan, sp, limit);
            let end = self.b.ins().load(I64, mem(), self.vm, layout::VM_STACK_END);
            let top = self.b.ins().iadd_imm_s(self.base, 8 * room(self.plan, self.p) as i64);
            let full = self.b.ins().icmp(IntCC::UnsignedGreaterThan, top, end);
            let no = self.b.ins().bor(low, full);
            let (out, cont) = (self.b.create_block(), self.b.create_block());
            self.b.set_cold_block(out);
            self.b.ins().brif(no, out, &[], cont, &[]);
            self.b.switch_to_block(out);
            let leave = self.k32(tsundere_core::object::JIT_LEAVE as i64);
            self.out(leave);
            self.b.switch_to_block(cont);
        }
        // The typed arrays of the registers that hold the same value throughout, tested once.
        for &r in &self.plan.invariant {
            self.facts[r] = Some(self.typed_fact(r));
        }
        self.coerce(0);
        self.b.ins().jump(start, &[]);
        self.unmark(0);
        self.blocks_of_plan(start);
        self.mark(crate::PART_RETURN);
        self.fill_ret_block();
        self.fill_out_block();
        self.b.seal_all_blocks();
        self.b.finalize(config);
        let mut spec = core::mem::take(&mut self.spec);
        spec.sort();
        spec.dedup_by_key(|s| s.0);
        Made { spec, vpcs: core::mem::take(&mut self.vpcs), sites: core::mem::take(&mut self.inline_sites) }
    }

    /// The plan's blocks, each from its state at entry (`start`: what block 0's first instruction
    /// continues in after its fuel check, which the entry skips).
    fn blocks_of_plan(&mut self, start: Block) {
        for bi in 0..self.blocks.len() {
            self.cur = bi;
            self.b.switch_to_block(self.blocks[bi]);
            self.reps = self.plan.block_in[bi].rep.clone();
            self.init = self.plan.block_in[bi].init.clone();
            self.some = self.plan.block_in[bi].some.clone();
            self.num_cache = None;
            self.konst.fill(None);
            let range = self.plan.range(bi);
            for n in range.clone() {
                let i = &self.plan.ins[n];
                self.drop_dead(i.pc);
                if self.fuel.is_some() {
                    self.burn(i.pc, (bi == 0 && n == range.start).then_some(start));
                }
                let edges = self.expect(i);
                self.at = n;
                // Only instructions that run no code and write no array keep what a `GetNum`
                // proved; one that writes its register drops it.
                let keeps = matches!(i.class, Class::F(..) | Class::W(..) | Class::WToF | Class::LoadI | Class::LoadK | Class::LoadPrim | Class::Move | Class::GetNum { .. });
                if !keeps {
                    self.num_cache = None;
                } else if !matches!(i.class, Class::GetNum { .. }) && self.num_cache.is_some_and(|c| c.0 == i.a()) {
                    self.num_cache = None;
                }
                self.ins(i, &edges);
                if !self.plan.ends_block(n) {
                    assert!(self.reps == edges.0.rep, "tsundere-jit: {}: code generation left the plan at pc {}", self.p.name, i.pc);
                    self.init = edges.0.init.clone();
                    self.some = edges.0.some.clone();
                }
            }
            let last = self.plan.last(bi);
            if !self.plan.ends_block(range.end - 1) {
                let next = self.plan.block_at[&last.next()];
                self.goto(next);
            }
        }
    }

    /// `State::drop_dead` before the instruction at `pc`: the uncounted registers nothing reads
    /// from here are forgotten.
    fn drop_dead(&mut self, pc: usize) {
        let live = self.plan.live[&pc];
        for r in 0..self.reps.len() {
            if self.reps[r] == Rep::Borrowed && !live.has(r) {
                self.reps[r] = Rep::Frame;
                self.init[r] = false;
                self.some[r] = false;
            }
        }
    }

    /// The states after `i` the plan computed: on its fall-through edge, and on its jump edge.
    fn expect(&self, i: &Ins) -> Edges {
        let mut st = State { rep: self.reps.clone(), init: self.init.clone(), some: self.some.clone() };
        let jump = plan::step(&mut st, i, self.p, false).unwrap();
        (st, jump)
    }

    // ---------------------------------------------------------------------------------------------
    // Constants and calls

    fn k64(&mut self, v: u64) -> ir::Value {
        self.b.ins().iconst(I64, v as i64)
    }

    fn k32(&mut self, v: i64) -> ir::Value {
        self.b.ins().iconst(I32, v)
    }

    /// The address of the instruction at `pc`.
    fn code_at(&mut self, pc: usize) -> ir::Value {
        let p = unsafe { self.p.code.as_ptr().add(pc) };
        self.k64(p as u64)
    }

    /// Calls the function at `addr` (`extern "C"`): a call of a symbol the module resolves to the
    /// address (`lib.rs`, `symbol`), so that no register holds the address. An address as a
    /// constant is a value Cranelift may hoist out of a loop and keep there, past what the loop's
    /// calls leave of the registers that survive them (a cold call's address once pushed the
    /// frame's base out of `fill`'s loop, 10 % of `intloop` compiled).
    fn call_fn(&mut self, addr: usize, params: &[ir::Type], ret: Option<ir::Type>, args: &[ir::Value]) -> Option<ir::Value> {
        // Whatever it may release or run, the uncounted registers are kept first.
        if !self.quiet && !self.releases_nothing(addr) {
            self.keep_all();
        }
        let key = (addr, params.to_vec(), ret);
        let fref = match self.imports.get(&key) {
            Some(f) => *f,
            None => {
                let mut sig = Signature::new(self.call_conv);
                sig.params.extend(params.iter().map(|t| AbiParam::new(*t)));
                sig.returns.extend(ret.map(AbiParam::new));
                let id = self.module.declare_function(&crate::symbol(addr), cranelift_module::Linkage::Import, &sig).expect("one signature per function of the VM");
                let f = self.module.declare_func_in_func(id, self.b.func);
                self.imports.insert(key, f);
                f
            }
        };
        self.prof_put(1, vmj::PROF_HELP | self.cur_op);
        let inst = self.b.ins().call(fref, args);
        self.prof_put(1, 0);
        self.prof_code();
        self.b.inst_results(inst).first().copied()
    }

    /// Whether the function of the VM at `addr` releases no value, writes no reference in the heap
    /// and runs no code of the program: the only calls made with uncounted registers as they are.
    fn releases_nothing(&self, addr: usize) -> bool {
        let f = &self.fns;
        [
            vmj::truthy as *const () as usize,
            vmj::strict_eq as *const () as usize,
            vmj::loose_eq_primitive as *const () as usize,
            vmj::prove_fields as *const () as usize,
            vmj::check_kept as *const () as usize,
            vmj::math_f as *const () as usize,
            vmj::quick_get as *const () as usize,
            vmj::quick_map_has as *const () as usize,
            vmj::quick_set_has as *const () as usize,
            f.fmod,
            f.to_int32,
            f.mul_wrap,
            f.sin,
            f.cos,
        ]
        .contains(&addr)
    }

    /// Keeps every uncounted register: each counted and stored in its frame slot by one call
    /// (`vmj::keep_regs`), its representation as it was (the variable still holds the value; the
    /// frame's slot, stale before, now holds it too, with the count).
    fn keep_all(&mut self) {
        let regs: Vec<usize> = (0..self.reps.len()).filter(|&r| self.reps[r] == Rep::Borrowed).collect();
        if regs.is_empty() {
            return;
        }
        let was = self.mark(crate::PART_KEEP);
        self.keep_all_of(regs);
        self.unmark(was);
    }

    fn keep_all_of(&mut self, regs: Vec<usize>) {
        // `TSUN_DERE_COUNT=1`: the calls of `keep_regs`, by the instruction that makes them.
        self.count(KEPT[regs.len().min(KEPT.len()) - 1], (self.cur_op >> 8) as usize);
        let size = (16 * self.reps.len().max(1)) as u32;
        let slot = *self.kept.get_or_insert_with(|| self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, size, 3)));
        for (j, &r) in regs.iter().enumerate() {
            let v = self.bits(r);
            let k = self.k64(r as u64);
            self.b.ins().stack_store(I64, k, slot, (16 * j) as i32);
            self.b.ins().stack_store(I64, v, slot, (16 * j + 8) as i32);
        }
        let at = self.b.ins().stack_addr(I64, slot, 0);
        let n = self.k64(regs.len() as u64);
        let base = self.base;
        let quiet = core::mem::replace(&mut self.quiet, true);
        self.call_fn(vmj::keep_regs as *const () as usize, &[I64, I64, I64], None, &[base, at, n]);
        self.quiet = quiet;
    }

    /// Keeps the uncounted registers `regs` for good: counted, stored, `Loaded`. One or two
    /// inline; more by `keep_all`'s one call, which keeps the others too.
    fn settle(&mut self, regs: &[usize]) {
        if regs.is_empty() {
            return;
        }
        if regs.len() > 2 {
            self.keep_all();
            for &r in regs {
                self.reps[r] = Rep::Loaded;
            }
            return;
        }
        let was = self.mark(crate::PART_KEEP);
        self.settle_inline(regs);
        self.unmark(was);
    }

    fn settle_inline(&mut self, regs: &[usize]) {
        // A register whose slot already holds its value (kept before, or `Loaded` on a path
        // into a join) has its count there: nothing to do. Else its count, then (every count
        // taken) its store, which releases what the slot held.
        let vals: Vec<ir::Value> = regs.iter().map(|&r| self.bits(r)).collect();
        let olds: Vec<ir::Value> = regs.iter().map(|&r| self.load_slot(r)).collect();
        let diff: Vec<ir::Value> = vals.iter().zip(&olds).map(|(&v, &old)| self.b.ins().icmp(IntCC::NotEqual, v, old)).collect();
        for (&v, &d) in vals.iter().zip(&diff) {
            let (inc, cont) = (self.b.create_block(), self.b.create_block());
            self.b.ins().brif(d, inc, &[], cont, &[]);
            self.b.switch_to_block(inc);
            self.incref_if_heap(v);
            self.b.ins().jump(cont, &[]);
            self.b.switch_to_block(cont);
        }
        for &r in regs {
            self.reps[r] = Rep::Loaded;
        }
        for (k, &r) in regs.iter().enumerate() {
            let (put, cont) = (self.b.create_block(), self.b.create_block());
            self.b.ins().brif(diff[k], put, &[], cont, &[]);
            self.b.switch_to_block(put);
            self.b.ins().store(mem(), vals[k], self.base, (8 * r) as i32);
            self.release_if_heap(olds[k]);
            self.b.ins().jump(cont, &[]);
            self.b.switch_to_block(cont);
        }
    }

    /// `settle` of every uncounted register: before an instruction that does not run with them.
    fn settle_all(&mut self) {
        let regs: Vec<usize> = (0..self.reps.len()).filter(|&r| self.reps[r] == Rep::Borrowed).collect();
        self.settle(&regs);
    }

    /// A measuring build: the word `which` of what compiled code does (`vmj::profile_jit`) is `v`
    /// from here.
    pub(super) fn prof_put(&mut self, which: usize, v: u64) {
        if let Some(w) = self.prof {
            let at = self.k64(w[which] as u64);
            let v = self.k64(v);
            self.b.ins().store(mem(), v, at, 0);
        }
    }

    /// A measuring build: this function's machine code is the innermost compiled frame from here
    /// (at its entry, after a call).
    pub(super) fn prof_code(&mut self) {
        self.prof_put(0, self.p as *const Proto as u64);
    }

    // ---------------------------------------------------------------------------------------------
    // Registers

    fn load_slot(&mut self, r: usize) -> ir::Value {
        self.b.ins().load(I64, mem(), self.base, (8 * r) as i32)
    }

    /// `bits` of a register with its representation left as it is (a `Frame` one loaded, not
    /// `Loaded`): what an instruction the plan runs as a step reads when it is written inline
    /// (`def_field`, `init_fields`), the plan's registers being the step's.
    fn peek_bits(&mut self, r: usize) -> ir::Value {
        match self.reps[r] {
            Rep::Frame => self.load_slot(r),
            _ => self.bits(r),
        }
    }

    /// The `Value` bits of a register; a `Frame` one is loaded and becomes `Loaded`, a compiled
    /// one is boxed (it stays what it is).
    fn bits(&mut self, r: usize) -> ir::Value {
        match self.reps[r] {
            Rep::Frame => {
                let v = self.load_slot(r);
                self.b.def_var(self.vb[r], v);
                self.reps[r] = Rep::Loaded;
                v
            }
            Rep::Int => {
                let x = self.b.use_var(self.vi[r]);
                self.box_int(x)
            }
            // A constant's bits are an integer constant: Cranelift makes one again where it is
            // used, where it keeps a double's bits live across a loop of calls (the arguments of
            // `f(i, 1.5, 2.5, 3.5)`: three registers fewer for the loop).
            Rep::Float if let Some(k) = self.konst[r] => self.k64(k),
            Rep::Float => {
                let x = self.b.use_var(self.vf[r]);
                self.b.ins().bitcast(I64, MemFlagsData::new(), x)
            }
            Rep::Loaded | Rep::Boxed => {
                // An instance not made is no value until it is made (`scalar.rs`): the plan proved
                // nothing reads it as one.
                assert!(self.virt.iter().all(|(x, _)| *x != r), "tsundere-jit: {}: r{r}, an instance not made, read as a value", self.p.name);
                self.b.use_var(self.vb[r])
            }
            Rep::Borrowed => {
                let v = self.b.use_var(self.vb[r]);
                if self.check {
                    let at = self.k64((self.plan.ins[self.at].pc as u64) << 8 | r as u64);
                    self.call_fn(vmj::check_kept as *const () as usize, &[I64, I64], None, &[v, at]);
                }
                v
            }
        }
    }

    /// The register as a double (`as_double`).
    fn f(&mut self, r: usize) -> ir::Value {
        match self.reps[r] {
            Rep::Float => self.b.use_var(self.vf[r]),
            Rep::Int => unreachable!("r{r} read as a double while Int"),
            _ => {
                let v = self.bits(r);
                self.b.ins().bitcast(F64, MemFlagsData::new(), v)
            }
        }
    }

    /// The register as an int32 (`as_int`: the low 32 bits).
    fn w(&mut self, r: usize) -> ir::Value {
        match self.reps[r] {
            Rep::Int => self.b.use_var(self.vi[r]),
            Rep::Float => unreachable!("r{r} read as an int32 while Float"),
            _ => {
                let v = self.bits(r);
                self.b.ins().ireduce(I32, v)
            }
        }
    }

    fn box_int(&mut self, x: ir::Value) -> ir::Value {
        let x = self.b.ins().uextend(I64, x);
        self.b.ins().bor_imm_s(x, INT_BASE as i64)
    }

    fn set(&mut self, r: usize, rep: Rep, v: ir::Value) {
        self.konst[r] = None;
        let var = match rep {
            Rep::Int => self.vi[r],
            Rep::Float => self.vf[r],
            Rep::Boxed | Rep::Loaded | Rep::Borrowed => self.vb[r],
            Rep::Frame => unreachable!("r{r} written as Frame"),
        };
        self.b.def_var(var, v);
        self.reps[r] = rep;
    }

    fn kf(&mut self, n: usize) -> ir::Value {
        self.b.ins().f64const(self.p.k[n].as_double())
    }

    fn kw(&mut self, n: usize) -> ir::Value {
        self.b.ins().iconst(I32, self.p.k[n].as_int() as i64)
    }

    // ---------------------------------------------------------------------------------------------
    // Values and counts

    fn is_heap(&mut self, v: ir::Value) -> ir::Value {
        let first = self.k64(HEAP_FIRST);
        let t = self.b.ins().isub(v, first);
        self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, t, HEAP_SPAN as i64)
    }

    /// `Value::is_object`.
    fn is_object(&mut self, v: ir::Value) -> ir::Value {
        let first = self.k64(HEAP_FIRST);
        let t = self.b.ins().isub(v, first);
        self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, t, PTR_MASK as i64)
    }

    fn is_int(&mut self, v: ir::Value) -> ir::Value {
        self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, v, INT_BASE as i64)
    }

    fn is_double(&mut self, v: ir::Value) -> ir::Value {
        self.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, v, DEFAULT_NAN as i64)
    }

    /// The cell a heap value points to.
    fn ptr(&mut self, v: ir::Value) -> ir::Value {
        self.b.ins().band_imm_u(v, PTR_MASK as i64)
    }

    /// `incref_if_heap`.
    fn incref_if_heap(&mut self, v: ir::Value) {
        let heap = self.is_heap(v);
        let (inc, cont) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(heap, inc, &[], cont, &[]);
        self.b.switch_to_block(inc);
        let p = self.ptr(v);
        let rc = self.b.ins().load(I32, mem(), p, layout::RC);
        let rc = self.b.ins().iadd_imm_s(rc, 1);
        self.b.ins().store(mem(), rc, p, layout::RC);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    /// Releases `v` if it is a heap value (its count is the caller's).
    fn release_if_heap(&mut self, v: ir::Value) {
        let was = self.mark(crate::PART_RELEASE);
        self.release_if_heap_of(v);
        self.unmark(was);
    }

    fn release_if_heap_of(&mut self, v: ir::Value) {
        let heap = self.is_heap(v);
        let (rel, cont) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(heap, rel, &[], cont, &[]);
        self.b.switch_to_block(rel);
        self.call_fn(vmj::release as *const () as usize, &[I64], None, &[v]);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    /// Gives back the count of `v` (the caller's) where uncounted registers may be live: inline when
    /// it is not the last, which frees nothing and so no value they read; the last through the VM
    /// (`release_if_heap`: kept first, `call_fn`), which the instruction at `pc` counts.
    fn drop_count(&mut self, v: ir::Value, pc: usize) {
        let heap = self.is_heap(v);
        let (cell, dec, last, cont) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(last);
        self.b.ins().brif(heap, cell, &[], cont, &[]);
        self.b.switch_to_block(cell);
        let p = self.ptr(v);
        let rc = self.b.ins().load(I32, mem(), p, layout::RC);
        let one = self.b.ins().icmp_imm_u(IntCC::Equal, rc, 1);
        self.b.ins().brif(one, last, &[], dec, &[]);
        self.b.switch_to_block(dec);
        let rc = self.b.ins().iadd_imm_s(rc, -1);
        self.b.ins().store(mem(), rc, p, layout::RC);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(last);
        self.count("last count given back through the VM", pc);
        self.call_fn(vmj::release as *const () as usize, &[I64], None, &[v]);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    /// Before plain stores into the slots at `at + offs`, above this function's registers: when
    /// one of them holds a heap value, the `count` slots from `at` are made to hold nothing to
    /// release (`vmj::clear_slots`, from a cold block) and the call goes to `generic` (the VM's
    /// call, nothing done yet), whose values are live across a call already: the next pass finds
    /// the slots clear. Such a value is a dead register of an interpreted frame further out,
    /// which the frame rules let lie above the frames inside it; a plain store over it would lose
    /// its count. One test on the way.
    fn clear_above(&mut self, at: ir::Value, offs: &[i32], count: usize, generic: Block) {
        // `is_heap` of each, as one compare: the least of their distances above the first heap
        // tag.
        let mut least = None;
        for &off in offs {
            let v = self.b.ins().load(I64, mem(), at, off);
            let first = self.k64(HEAP_FIRST);
            let t = self.b.ins().isub(v, first);
            least = Some(match least {
                None => t,
                Some(l) => self.b.ins().umin(l, t),
            });
        }
        let Some(least) = least else { return };
        let any = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, least, HEAP_SPAN as i64);
        let (clear, cont) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(clear);
        self.b.ins().brif(any, clear, &[], cont, &[]);
        self.b.switch_to_block(clear);
        let n = self.k64(count as u64);
        self.call_fn(vmj::clear_slots as *const () as usize, &[I64, I64], None, &[at, n]);
        self.b.ins().jump(generic, &[]);
        self.b.switch_to_block(cont);
    }

    /// `set` at `addr + off`: stores `v`, which has its count, and releases the old value.
    fn set_at(&mut self, addr: ir::Value, off: i32, v: ir::Value) {
        let old = self.b.ins().load(I64, mem(), addr, off);
        self.b.ins().store(mem(), v, addr, off);
        self.release_if_heap(old);
    }

    /// `set(base + r, v)`: the frame slot takes `v`, which has its count. An uncounted value the
    /// register held is replaced here: forgotten first, so that the release of what the slot held
    /// does not keep it (`call_fn`), which would store it back over `v`.
    fn set_frame(&mut self, r: usize, v: ir::Value) {
        if self.reps[r] == Rep::Borrowed {
            self.reps[r] = Rep::Frame;
        }
        self.set_at(self.base, (8 * r) as i32, v);
    }

    /// R[A] = `v`, a value that may be a heap value, written to the frame at once (`counted`: `v`
    /// already has a count of its own; otherwise it gets one).
    fn write_through(&mut self, r: usize, v: ir::Value, counted: bool) {
        if !counted {
            self.incref_if_heap(v);
        }
        self.set_frame(r, v);
        self.set(r, Rep::Loaded, v);
    }

    /// R[A] = `v`, a value read from a place that holds it with a count (a field, a slot, another
    /// register): uncounted in an instruction that keeps such values (`Ins::keeps`), else written
    /// through.
    fn held(&mut self, i: &Ins, v: ir::Value) {
        if i.keeps {
            self.set(i.a(), Rep::Borrowed, v);
        } else {
            self.write_through(i.a(), v, false);
        }
    }

    /// Stores a compiled register to the frame (its representation stays: it is still exact). An
    /// uncounted one is not this function's to store: `call_fn` and `exit` keep those.
    fn spill(&mut self, r: usize) {
        if matches!(self.reps[r], Rep::Int | Rep::Float | Rep::Boxed) {
            let v = self.bits(r);
            self.set_frame(r, v);
        }
    }

    fn spill_all(&mut self) {
        let all: Vec<usize> = (0..self.reps.len()).collect();
        self.spill_many(&all);
    }

    /// The function's scratch stack slot (see `scratch`): room for a pair of words per register.
    fn scratch(&mut self) -> ir::StackSlot {
        let size = (16 * self.reps.len().max(1)) as u32;
        *self.scratch.get_or_insert_with(|| self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, size, 3)))
    }

    /// `spill` of each of `regs`: inline for one or two, else gathered on the stack and stored by
    /// one call (`vmj::store_regs`): the code of an exit stays small.
    fn spill_many(&mut self, regs: &[usize]) {
        let mut ssa: Vec<usize> = regs.iter().copied().filter(|&r| matches!(self.reps[r], Rep::Int | Rep::Float | Rep::Boxed)).collect();
        // Each once: the scratch slot has room for every register once.
        ssa.sort_unstable();
        ssa.dedup();
        if ssa.len() <= 2 {
            for r in ssa {
                self.spill(r);
            }
            return;
        }
        let slot = self.scratch();
        for (j, &r) in ssa.iter().enumerate() {
            let v = self.bits(r);
            let k = self.k64(r as u64);
            self.b.ins().stack_store(I64, k, slot, (16 * j) as i32);
            self.b.ins().stack_store(I64, v, slot, (16 * j + 8) as i32);
        }
        let at = self.b.ins().stack_addr(I64, slot, 0);
        let n = self.k64(ssa.len() as u64);
        let base = self.base;
        self.call_fn(vmj::store_regs as *const () as usize, &[I64, I64, I64], None, &[base, at, n]);
    }

    /// The stores before the VM runs an instruction with these effects.
    fn spill_for(&mut self, e: &Effects) {
        if e.all {
            self.spill_all();
        } else {
            let regs: Vec<usize> = e.reads.iter().chain(&e.writes).copied().collect();
            self.spill_many(&regs);
        }
    }

    /// After the VM ran it: what it wrote is the frame's.
    fn vm_wrote(&mut self, e: &Effects) {
        if e.all {
            self.reps.fill(Rep::Frame);
        } else {
            for &r in &e.writes {
                self.reps[r] = Rep::Frame;
            }
        }
    }

    /// NaN as `Value::number` makes it: every NaN becomes the one pattern.
    fn canonical(&mut self, x: ir::Value) -> ir::Value {
        let nan = self.b.ins().f64const(f64::NAN);
        let un = self.b.ins().fcmp(FloatCC::Unordered, x, x);
        self.b.ins().select(un, nan, x)
    }

    // ---------------------------------------------------------------------------------------------
    // Control flow

    /// Before leaving the current block toward block `s`: what `s` expects in another
    /// representation is made so here.
    fn coerce(&mut self, s: usize) {
        let was = self.mark(crate::PART_EDGE);
        self.coerce_of(s);
        self.unmark(was);
    }

    fn coerce_of(&mut self, s: usize) {
        let live = self.plan.live[&self.plan.ins[self.plan.starts[s]].pc];
        for r in 0..self.reps.len() {
            let (cur, want) = (self.reps[r], self.plan.block_in[s].rep[r]);
            match (cur, want) {
                _ if cur == want => {}
                // Dead in `s` (`plan::liveness`): its stale frame value stays.
                (_, Rep::Frame) if !live.has(r) => {}
                // Written on no path to this edge (`plan::join_reg`): a zero of what `s` expects.
                _ if !self.some[r] => match want {
                    Rep::Frame => {}
                    Rep::Loaded => {
                        let v = self.load_slot(r);
                        self.b.def_var(self.vb[r], v);
                    }
                    Rep::Int => {
                        let z = self.k32(0);
                        self.b.def_var(self.vi[r], z);
                    }
                    Rep::Float => {
                        let z = self.b.ins().f64const(0.0);
                        self.b.def_var(self.vf[r], z);
                    }
                    Rep::Boxed => {
                        let z = self.k64(0);
                        self.b.def_var(self.vb[r], z);
                    }
                    Rep::Borrowed => {
                        let z = self.k64(0);
                        self.b.def_var(self.vb[r], z);
                    }
                },
                (Rep::Frame, Rep::Loaded) => {
                    let v = self.load_slot(r);
                    self.b.def_var(self.vb[r], v);
                }
                (Rep::Int | Rep::Float, Rep::Boxed) => {
                    let v = self.bits(r);
                    self.b.def_var(self.vb[r], v);
                }
                (Rep::Int | Rep::Float | Rep::Boxed, Rep::Loaded) => {
                    let v = self.bits(r);
                    self.set_frame(r, v);
                    self.b.def_var(self.vb[r], v);
                }
                // Any value as an uncounted one: its bits in the boxed variable (a `Loaded`
                // register's and a `Boxed` one's are there; the frame's slot keeps what it holds).
                (Rep::Loaded | Rep::Boxed, Rep::Borrowed) => {}
                (Rep::Frame, Rep::Borrowed) => {
                    let v = self.load_slot(r);
                    self.b.def_var(self.vb[r], v);
                }
                (Rep::Int | Rep::Float, Rep::Borrowed) => {
                    let v = self.bits(r);
                    self.b.def_var(self.vb[r], v);
                }
                _ => unreachable!(
                    "tsundere-jit: {}: r{r} is {cur:?} on an edge from block {} (pc {}) into block {s} (pc {}) that has it {want:?}",
                    self.p.name,
                    self.cur,
                    self.plan.ins[self.plan.starts[self.cur]].pc,
                    self.plan.ins[self.plan.starts[s]].pc
                ),
            }
        }
    }

    fn goto(&mut self, s: usize) {
        self.coerce(s);
        self.b.ins().jump(self.blocks[s], &[]);
    }

    /// Goes to block `s` from a path whose state must be `want`.
    fn goto_as(&mut self, s: usize, want: &State) {
        assert!(self.reps == want.rep, "tsundere-jit: {}: an edge left the plan", self.p.name);
        let init = core::mem::replace(&mut self.init, want.init.clone());
        let some = core::mem::replace(&mut self.some, want.some.clone());
        self.goto(s);
        self.init = init;
        self.some = some;
    }

    /// The successors of the current block: (fall-through, jump).
    fn succs(&self) -> (usize, usize) {
        let (f, j) = self.plan.succs(self.cur);
        (f.unwrap(), j.unwrap())
    }

    /// A conditional jump on `c` (negated when `neg`): the jump target, else the next block. Both
    /// edges have the current state.
    fn branch(&mut self, c: ir::Value, neg: bool) {
        let (fall, taken) = self.succs();
        self.coerce(fall);
        self.coerce(taken);
        let (yes, no) = if neg { (fall, taken) } else { (taken, fall) };
        self.b.ins().brif(c, self.blocks[yes], &[], self.blocks[no], &[]);
    }

    /// A new block, and a jump to it from the current one; it becomes the current one.
    fn continue_in(&mut self) -> Block {
        let next = self.b.create_block();
        self.b.ins().jump(next, &[]);
        self.b.switch_to_block(next);
        next
    }

    // ---------------------------------------------------------------------------------------------
    // Leaving compiled code

    /// Whether a handler of the function covers the instruction at `pc`.
    fn handled(&self, pc: usize) -> bool {
        self.p.handlers.iter().any(|h| (h.start as usize) <= pc && pc < h.end as usize)
    }

    /// Leaves compiled code before the instruction at `pc`, or (`throw`) with the exception it
    /// raised pending: stores the compiled registers and returns.
    fn exit(&mut self, pc: usize, throw: bool) {
        let was = self.mark(crate::PART_EXIT);
        self.exit_of(pc, throw);
        self.unmark(was);
    }

    fn exit_of(&mut self, pc: usize, throw: bool) {
        self.count(if throw { "exit (exception)" } else { "exit" }, pc);
        // An instance not made, which the interpreter would find in a register: made there.
        if !self.virt.is_empty() {
            self.virtual_exit(pc, throw);
        }
        if !throw || self.handled(pc) {
            // What the interpreter can read from `pc` on (a handler's registers included).
            // What the interpreter can read from `pc` on and the frame does not hold: the
            // uncounted registers (each gets its count before any store, whose release may be of
            // what held another) and the compiled ones. One store a register and one call
            // (`vmj::leave_regs`): an exit is code no hit path runs, and there is one at every guess.
            let live = self.plan.live.get(&pc).copied();
            let is_live = |r: usize| live.is_none_or(|l| l.has(r));
            let kept: Vec<usize> = (0..self.reps.len()).filter(|&r| self.reps[r] == Rep::Borrowed).collect();
            let plain: Vec<usize> = (0..self.reps.len()).filter(|&r| is_live(r) && matches!(self.reps[r], Rep::Int | Rep::Float | Rep::Boxed)).collect();
            if !kept.is_empty() || !plain.is_empty() {
                let slot = self.scratch();
                for &r in kept.iter().chain(&plain) {
                    let v = self.bits(r);
                    self.b.ins().stack_store(I64, v, slot, (8 * r) as i32);
                }
                let mut list = vec![kept.len() as u8, plain.len() as u8];
                list.extend(kept.iter().chain(&plain).map(|&r| r as u8));
                let at = *self.lists.entry(list).or_insert_with_key(|l| Box::leak(l.clone().into_boxed_slice()).as_ptr() as usize);
                let (base, vals, list) = (self.base, self.b.ins().stack_addr(I64, slot, 0), self.k64(at as u64));
                let quiet = core::mem::replace(&mut self.quiet, true);
                self.call_fn(vmj::leave_regs as *const () as usize, &[I64, I64, I64], None, &[base, vals, list]);
                self.quiet = quiet;
            }
        }
        let r = self.k32(pc as i64 | if throw { JIT_THROW as i64 } else { 0 });
        // Inside a body the frame is a callee's above its caller's, which hands it to the
        // interpreter and goes on after the call (`inline.rs`, `handover`).
        match &self.inl {
            Some(body) => {
                let handover = body.handover;
                let gid = self.k32(self.exit_gid as i64);
                self.b.ins().jump(handover, &[r.into(), gid.into()]);
            }
            None => {
                self.out(r);
            }
        }
    }

    /// Leaves before the instruction at `pc` because what it was compiled for did not hold (a
    /// guess: a proof, a cached form, an operand's kind): an `exit` the JIT counts (`left`), which
    /// compiles the function again with `pc` and `with` generic once it happened too often.
    pub(super) fn guess_failed(&mut self, pc: usize, with: Vec<u32>) {
        let at = self.vpc(pc);
        let with = with.into_iter().map(|w| self.vpc(w as usize)).collect();
        self.spec.push((at, with));
        // One exit an instruction and a state: its second guard jumps to the first one's.
        if let Some((block, reps)) = self.guess_exits.get(&pc)
            && *reps == self.reps
        {
            let block = *block;
            self.b.ins().jump(block, &[]);
            return;
        }
        let block = self.b.create_block();
        self.b.set_cold_block(block);
        self.b.ins().jump(block, &[]);
        self.b.switch_to_block(block);
        self.guess_exits.insert(pc, (block, self.reps.clone()));
        self.exit_gid = if self.inl.is_some() { at } else { 0 };
        self.exit(pc, false);
        self.exit_gid = 0;
    }

    /// The name the JIT's records give the guess at `pc` of the code being generated: `pc` in the
    /// function's own code; inside a body, its site's path and `pc` as one index (`INLINE_PC`).
    pub(super) fn vpc(&mut self, pc: usize) -> u32 {
        let Some(body) = &self.inl else { return pc as u32 };
        let key = (body.path.clone(), pc as u32);
        if let Some(&v) = self.vpc_of.get(&key) {
            return v;
        }
        let v = INLINE_PC | self.vpcs.len() as u32;
        self.vpcs.push(key.clone());
        self.vpc_of.insert(key, v);
        v
    }

    /// Leaves as `exit` when `c` is set, else continues in a new block.
    fn exit_if(&mut self, c: ir::Value, pc: usize, throw: bool) {
        let out = self.b.create_block();
        self.b.set_cold_block(out);
        let cont = self.b.create_block();
        self.b.ins().brif(c, out, &[], cont, &[]);
        self.b.switch_to_block(out);
        let saved = self.reps.clone();
        self.exit(pc, throw);
        self.reps = saved;
        self.b.switch_to_block(cont);
    }

    /// Leaves with `JIT_THROW` when `v` is `EXCEPTION` (a slow path raised).
    fn throw_if_exception(&mut self, v: ir::Value, pc: usize) {
        let c = self.b.ins().icmp_imm_u(IntCC::Equal, v, Value::EXCEPTION.bits() as i64);
        self.exit_if(c, pc, true);
    }

    /// Leaves before the instruction at `pc` when the VM did nothing for it (`vmj::LEAVE`).
    fn leave_if(&mut self, v: ir::Value, pc: usize) {
        let c = self.b.ins().icmp_imm_u(IntCC::Equal, v, vmj::LEAVE as i64);
        self.exit_if(c, pc, false);
    }

    /// The fuel check before the instruction at `pc`: count one boundary; at zero, restart the
    /// counter and leave.
    fn burn(&mut self, pc: usize, cont: Option<Block>) {
        let fuel = self.fuel.unwrap();
        let addr = self.k64(fuel.counter as u64);
        let n = self.b.ins().load(I64, mem(), addr, 0);
        let n = self.b.ins().iadd_imm_s(n, -1);
        self.b.ins().store(mem(), n, addr, 0);
        let zero = self.b.ins().icmp_imm_s(IntCC::Equal, n, 0);
        let out = self.b.create_block();
        self.b.set_cold_block(out);
        let cont = cont.unwrap_or_else(|| self.b.create_block());
        self.b.ins().brif(zero, out, &[], cont, &[]);
        self.b.switch_to_block(out);
        let reset = self.b.ins().iconst(I64, fuel.reset);
        self.b.ins().store(mem(), reset, addr, 0);
        let saved = self.reps.clone();
        self.exit(pc, false);
        self.reps = saved;
        self.b.switch_to_block(cont);
    }

    /// `hit`, unless the fuel mode sends this guard to its slow path (every third guard
    /// compiled code passes): the slow path must compute what the fast one does.
    fn guard(&mut self, hit: ir::Value) -> ir::Value {
        let Some(fuel) = self.fuel else { return hit };
        let addr = self.k64(fuel.guards as u64);
        let n = self.b.ins().load(I64, mem(), addr, 0);
        let n = self.b.ins().iadd_imm_s(n, -1);
        let zero = self.b.ins().icmp_imm_s(IntCC::Equal, n, 0);
        let three = self.b.ins().iconst(I64, 3);
        let next = self.b.ins().select(zero, three, n);
        self.b.ins().store(mem(), next, addr, 0);
        let not_forced = self.b.ins().bxor_imm_s(zero, 1);
        self.b.ins().band(hit, not_forced)
    }

    /// Stores undefined at `addr + off` as two 32-bit immediates: a 64-bit constant needs a
    /// register, which Cranelift hoists out of a loop and keeps there (a store's operand is not
    /// made again where it is used), past what the loop's calls leave of the registers.
    fn store_undef(&mut self, addr: ir::Value, off: i32) {
        let bits = Value::UNDEFINED.bits();
        let lo = self.b.ins().iconst(I32, bits as u32 as i32 as i64);
        let hi = self.b.ins().iconst(I32, (bits >> 32) as u32 as i32 as i64);
        self.b.ins().store(mem(), lo, addr, off);
        self.b.ins().store(mem(), hi, addr, off + 4);
    }

    /// `guard` of a condition that holds: false every third time in the fuel mode, true else (no
    /// code without fuel).
    fn guard_forced(&mut self) -> ir::Value {
        let t = self.b.ins().iconst(I8, 1);
        self.guard(t)
    }

    /// With `TSUN_DERE_COUNT=1`: one more pass of compiled code through this site (`crate::count`).
    fn count(&mut self, what: &'static str, pc: usize) {
        if !crate::counting() {
            return;
        }
        let name = self.inl.as_ref().map_or(self.p.name.as_str(), |b| b.name.as_str());
        let at = crate::count_site(name, pc, what, crate::plan::op_name(self.p.code[pc]));
        let addr = self.k64(at as u64);
        let n = self.b.ins().load(I64, mem(), addr, 0);
        let n = self.b.ins().iadd_imm_s(n, 1);
        self.b.ins().store(mem(), n, addr, 0);
    }

    // ---------------------------------------------------------------------------------------------
    // Steps: an instruction through the interpreter's handler

    /// Runs the instruction through its handler (`STEPS`): the registers it uses are stored
    /// first, what it writes is the frame's after. Leaves when it raised. Returns the index of the
    /// instruction the handler went on to.
    fn step_vm(&mut self, i: &Ins) -> ir::Value {
        let mut e = plan::effects_of(i.w, self.p);
        if let Some(r) = plan::key_reg(&self.p.code, i.pc) {
            e.reads.push(r);
        }
        self.spill_for(&e);
        let r = self.step_call(i);
        self.vm_wrote(&e);
        r
    }

    /// The call of the handler of `i` as a step, the registers it reads already in the frame: the
    /// index of the instruction it went on to (it leaves compiled code when it raised).
    fn step_call(&mut self, i: &Ins) -> ir::Value {
        self.count("step", i.pc);
        let f = vmj::STEPS[i.op() as usize].expect("a step of an opcode that has none") as usize;
        let pc = self.code_at(i.pc);
        let (base, vm) = (self.base, self.vm);
        let r = self.call_fn(f, &[I64, I64, I64], Some(I32), &[pc, base, vm]).unwrap();
        let threw = self.b.ins().icmp_imm_u(IntCC::Equal, r, JIT_THROW as i64);
        self.exit_if(threw, i.pc, true);
        r
    }

    /// `IterNext A B` + jump: the walk of an array without holes inline (`iter::step`'s own: the
    /// position an int32 in R[B + 1], the element at it read where it is and the position moved
    /// on; past the last element the array let go and the loop left), anything else (an array with
    /// holes, a string, a generator, a map's walk, the protocol) the handler's as a step. The
    /// registers are the frame's before and after, as a step's are.
    fn iter_next(&mut self, i: &Ins, edges: &Edges) {
        let e = plan::effects(i.w);
        self.spill_for(&e);
        let (a, it) = (i.a(), i.b());
        let (intb, objb, kindb, then, endb, slow, fb, tb) = (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
        );
        self.b.set_cold_block(slow);
        let state = self.load_slot(it + 1);
        let is_int = self.is_int(state);
        self.b.ins().brif(is_int, intb, &[], slow, &[]);
        self.b.switch_to_block(intb);
        let ix = self.b.ins().ireduce(I32, state);
        let x = self.load_slot(it);
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
        let kind = self.b.ins().band_imm_u(kind, Self::kind_word(0xff, kinds::HOLEY) as i64);
        let ok = self.b.ins().icmp_imm_u(IntCC::Equal, kind, Self::kind_word(kinds::ARRAY, 0) as i64);
        let ok = self.guard(ok);
        self.b.ins().brif(ok, kindb, &[], slow, &[]);
        self.b.switch_to_block(kindb);
        let len = self.b.ins().load(I32, mem(), xp, layout::ARRAY_LEN);
        let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, len);
        self.b.ins().brif(inside, then, &[], endb, &[]);

        self.b.switch_to_block(then);
        let at = self.elem_addr(xp, ix);
        let v = self.b.ins().load(I64, mem(), at, 0);
        self.incref_if_heap(v);
        self.set_frame(a, v);
        // The position after it: an int32 over an int32, nothing to release.
        let next = self.b.ins().iadd_imm_s(ix, 1);
        let next = self.box_int(next);
        self.b.ins().store(mem(), next, self.base, (8 * (it + 1)) as i32);
        self.b.ins().jump(tb, &[]);

        // Past the last element: the iterator is finished (its register undefined, the array let go).
        self.b.switch_to_block(endb);
        let undef = self.k64(Value::UNDEFINED.bits());
        self.set_frame(it, undef);
        self.b.ins().jump(fb, &[]);

        self.b.switch_to_block(slow);
        let r = self.step_call(i);
        let at_next = self.b.ins().icmp_imm_u(IntCC::Equal, r, i.next() as i64);
        self.b.ins().brif(at_next, fb, &[], tb, &[]);

        self.vm_wrote(&e);
        self.init = edges.0.init.clone();
        self.some = edges.0.some.clone();
        let (fall, taken) = self.succs();
        self.b.switch_to_block(fb);
        self.goto(fall);
        self.b.switch_to_block(tb);
        self.goto(taken);
    }

    /// `IterInit A`: an array the VM walks itself (`iter::walks`: its `[Symbol.iterator]` the
    /// realm's) starts its walk inline, the position 0 in R[A + 1]; anything else is the handler's
    /// as a step.
    fn iter_init(&mut self, i: &Ins) {
        let e = plan::effects(i.w);
        self.spill_for(&e);
        let a = i.a();
        let (fast, slow, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let x = self.load_slot(a);
        let walks = self.call_fn(vmj::walks_array as *const () as usize, &[I64], Some(I32), &[x]).unwrap();
        self.b.ins().brif(walks, fast, &[], slow, &[]);
        self.b.switch_to_block(fast);
        let zero = self.k64(Value::int(0).bits());
        self.set_frame(a + 1, zero);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(slow);
        self.step_call(i);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
        self.vm_wrote(&e);
    }

    // ---------------------------------------------------------------------------------------------
    // Instructions

    fn ins(&mut self, i: &Ins, edges: &Edges) {
        self.cur_op = (i.pc as u64 & 0xffff_ffff) << 8 | i.op() as u8 as u64;
        if !i.keeps {
            self.settle_all();
        }
        // `TSUN_DERE_SIZES=1`: the IR this instruction is given, counted under its opcode.
        if crate::sizes_on() {
            let before = self.b.func.dfg.num_insts();
            self.loc = i.op() as u8 as u32 + 1;
            self.b.set_srcloc(ir::SourceLoc::new(self.loc));
            self.ins_of(i, edges);
            self.loc = 0;
            self.b.set_srcloc(ir::SourceLoc::new(0));
            crate::size_of_op(i.name(), self.b.func.dfg.num_insts() - before);
            return;
        }
        self.ins_of(i, edges)
    }

    fn ins_of(&mut self, i: &Ins, edges: &Edges) {
        // A field of an instance not made: its variable (`scalar.rs`).
        if !self.virt.is_empty() && self.virtual_access(i, edges) {
            return;
        }
        match i.class {
            Class::F(op, rhs) => {
                let x = self.f(i.b());
                let y = match rhs {
                    Rhs::Reg => self.f(i.c()),
                    _ => self.kf(i.c()),
                };
                let r = match op {
                    FOp::Add => self.b.ins().fadd(x, y),
                    FOp::Sub => self.b.ins().fsub(x, y),
                    FOp::Mul => self.b.ins().fmul(x, y),
                    FOp::Div => self.b.ins().fdiv(x, y),
                    FOp::Mod => self.call_fn(self.fns.fmod, &[F64, F64], Some(F64), &[x, y]).unwrap(),
                };
                self.set(i.a(), Rep::Float, r);
            }
            Class::W(op, rhs) => self.int_op(i, op, rhs),
            Class::WToF => {
                let x = self.w(i.b());
                let v = self.b.ins().fcvt_from_sint(F64, x);
                self.set(i.a(), Rep::Float, v);
            }
            Class::ToF64 => {
                let v = self.to_f64(i);
                self.set(i.a(), Rep::Float, v);
            }
            Class::ToI32 => {
                let v = self.to_i32(i);
                self.set(i.a(), Rep::Int, v);
            }
            Class::JF(j) => {
                let x = self.f(i.a());
                let y = if j.k { self.kf(i.b()) } else { self.f(i.b()) };
                let (x, y) = if j.swap { (y, x) } else { (x, y) };
                let cc = match j.cc {
                    Cc::Lt => FloatCC::LessThan,
                    Cc::Le => FloatCC::LessThanOrEqual,
                    Cc::Eq => FloatCC::Equal,
                };
                let c = self.b.ins().fcmp(cc, x, y);
                self.branch(c, j.neg);
            }
            Class::JW(j) => {
                let c = if j.cc == Cc::Eq {
                    // `x.0 == y.0`: on two int32 the bits are equal exactly when the ints are.
                    let ints = self.reps[i.a()] == Rep::Int && (j.k || self.reps[i.b()] == Rep::Int);
                    if ints {
                        let x = self.w(i.a());
                        let y = if j.k { self.kw(i.b()) } else { self.w(i.b()) };
                        self.b.ins().icmp(IntCC::Equal, x, y)
                    } else {
                        let x = self.bits(i.a());
                        let y = if j.k { self.k64(self.p.k[i.b()].bits()) } else { self.bits(i.b()) };
                        self.b.ins().icmp(IntCC::Equal, x, y)
                    }
                } else {
                    let x = self.w(i.a());
                    let y = if j.k { self.kw(i.b()) } else { self.w(i.b()) };
                    let (x, y) = if j.swap { (y, x) } else { (x, y) };
                    let cc = if j.cc == Cc::Lt { IntCC::SignedLessThan } else { IntCC::SignedLessThanOrEqual };
                    self.b.ins().icmp(cc, x, y)
                };
                self.branch(c, j.neg);
            }
            Class::Jmp => {
                let s = self.plan.block_at[&i.target.unwrap()];
                self.goto(s);
            }
            Class::StrCode => self.str_code(i, edges),
            Class::MathF => self.math_f(i, edges),
            Class::MathN => self.math_n(i, edges),
            Class::Move => {
                let (a, b) = (i.a(), i.b());
                match self.reps[b] {
                    Rep::Int => {
                        let v = self.b.use_var(self.vi[b]);
                        self.set(a, Rep::Int, v);
                    }
                    Rep::Float => {
                        let v = self.b.use_var(self.vf[b]);
                        self.set(a, Rep::Float, v);
                    }
                    Rep::Boxed => {
                        let v = self.b.use_var(self.vb[b]);
                        self.set(a, Rep::Boxed, v);
                    }
                    _ => {
                        let v = self.bits(b);
                        self.held(i, v);
                    }
                }
            }
            Class::LoadI => {
                let v = self.b.ins().iconst(I32, opcode::sbx(i.w) as i64);
                self.set(i.a(), Rep::Int, v);
            }
            Class::LoadK => {
                let k = self.p.k[opcode::bx(i.w)];
                if k.is_int() {
                    let v = self.b.ins().iconst(I32, k.as_int() as i64);
                    self.set(i.a(), Rep::Int, v);
                } else {
                    let v = self.b.ins().f64const(k.as_double());
                    self.set(i.a(), Rep::Float, v);
                    self.konst[i.a()] = Some(k.bits());
                }
            }
            Class::LoadKRef => {
                let v = self.k64(self.p.k[opcode::bx(i.w)].bits());
                self.held(i, v);
            }
            Class::LoadPrim => {
                let v = self.k64(Value::prim(i.b() as u32).bits());
                self.set(i.a(), Rep::Boxed, v);
            }
            Class::GetMod => {
                let addr = self.k64(unsafe { self.slots.add(opcode::bx(i.w)) } as u64);
                let v = self.b.ins().load(I64, mem(), addr, 0);
                self.held(i, v);
            }
            Class::SetMod => {
                let v = self.bits(i.a());
                self.incref_if_heap(v);
                let addr = self.k64(unsafe { self.slots.add(opcode::bx(i.w)) } as u64);
                self.set_at(addr, 0, v);
            }
            Class::GetUp | Class::SetUp => {
                // The running closure's captured cell B: in a body, of the closure its guard
                // proved (`inline.rs`).
                let cl = match &self.inl {
                    Some(body) => body.closure,
                    None => self.b.ins().load(I64, mem(), self.base, -24),
                };
                let cl = self.ptr(cl);
                let cell = self.b.ins().load(I64, mem(), cl, layout::UPVALUES + 8 * i.b() as i32);
                let cell = self.ptr(cell);
                if i.class == Class::GetUp {
                    let v = self.b.ins().load(I64, mem(), cell, layout::CELL_VALUE);
                    self.held(i, v);
                } else {
                    let v = self.bits(i.a());
                    self.incref_if_heap(v);
                    self.set_at(cell, layout::CELL_VALUE, v);
                }
            }
            Class::GetCell => {
                let cell = self.bits(i.b());
                let cell = self.ptr(cell);
                let v = self.b.ins().load(I64, mem(), cell, layout::CELL_VALUE);
                self.held(i, v);
            }
            Class::SetCell => {
                let cell = self.bits(i.a());
                let cell = self.ptr(cell);
                let v = self.bits(i.b());
                self.incref_if_heap(v);
                self.set_at(cell, layout::CELL_VALUE, v);
            }
            Class::Truthy { neg } => {
                let c = self.truthy(i.a());
                self.branch(c, neg);
            }
            Class::Nil { neg } => {
                let c = match self.reps[i.a()] {
                    Rep::Int | Rep::Float => self.b.ins().iconst(I8, 0),
                    _ => {
                        let v = self.bits(i.a());
                        let u = self.b.ins().icmp_imm_u(IntCC::Equal, v, Value::UNDEFINED.bits() as i64);
                        let n = self.b.ins().icmp_imm_u(IntCC::Equal, v, Value::NULL.bits() as i64);
                        self.b.ins().bor(u, n)
                    }
                };
                self.branch(c, neg);
            }
            Class::Eq { k, neg } => {
                let c = self.strict_eq(i, k);
                self.branch(c, neg);
            }
            Class::TypeIs { neg } => {
                let c = self.type_is(i.a(), i.b() as u32);
                self.branch(c, neg);
            }
            Class::NewEnd => self.new_end(i),
            Class::GetProp => self.get_prop(i),
            Class::SetProp => self.set_prop(i),
            Class::GetField(kind) => self.get_field(i, kind, edges),
            Class::SetField(kind) => self.set_field(i, kind),
            Class::GetDense(kind) => self.get_dense(i, kind, edges),
            Class::SetDense(kind) => self.set_dense(i, kind),
            Class::GetTyped(kind) => self.get_typed(i, kind, edges),
            Class::SetTyped(kind) => self.set_typed(i, kind),
            Class::LenW => self.len_w(i, edges),
            Class::GetNum { int, imm } => self.get_num(i, int, imm),
            Class::GetNums => self.get_nums(i),
            Class::GetElems => self.get_elems(i),
            Class::GetFieldNum { int } => self.get_field_num(i, int),
            Class::GetElemField { imm } => self.get_elem_field(i, imm),
            Class::GetPropNum => self.get_prop_num(i),
            Class::GetFieldD => self.get_field_decl(i),
            Class::SetFieldD => self.set_field_decl(i),
            Class::GetElem { imm } => self.get_elem(i, imm),
            Class::SetElem => self.set_elem(i),
            Class::SetNum { int } => self.set_num(i, int),
            Class::Arith(op, rhs) => self.arith(i, op, rhs),
            Class::Neg => self.neg(i),
            Class::NewArr => self.new_arr(i),
            Class::NewObj => self.new_obj(i),
            Class::NewArrK => self.new_arr_k(i),
            Class::NewTarget => self.new_target(i),
            Class::TypeOf => {
                let v = self.bits(i.b());
                let r = self.call_fn(vmj::type_of as *const () as usize, &[I64], Some(I64), &[v]).unwrap();
                self.write_through(i.a(), r, true);
            }
            Class::GetGlobal => {
                self.count("global read through the VM", i.pc);
                let (vm, base, pcp) = (self.vm, self.base, self.code_at(i.pc));
                let r = self.call_fn(vmj::get_global as *const () as usize, &[I64, I64, I64], Some(I64), &[vm, base, pcp]).unwrap();
                self.throw_if_exception(r, i.pc);
                self.write_through(i.a(), r, true);
            }
            Class::LooseEq { neg } => self.loose_eq(i, neg),
            Class::ToDense => self.to_dense(i),
            Class::Cmp(j) => self.cmp(i, j),
            Class::Call | Class::New => self.call(i),
            Class::CallI { n, rep } => self.call_import(i, n as usize, rep),
            Class::NewStruct => self.new_struct(i, edges),
            Class::GuardFn => self.guard_fn(i),
            Class::Step => self.step(i, edges),
            Class::Ret | Class::RetUndef if self.plan.own_ret => self.ret_done(i),
            Class::Ret => {
                let a = i.a();
                if self.reps[a] == Rep::Borrowed {
                    self.settle(&[a]);
                } else if !self.reps[a].in_frame() {
                    // Only the result: `op_ret` reads nothing else and releases the window.
                    let v = self.bits(a);
                    self.set_frame(a, v);
                }
                let pc = self.k32(i.pc as i64);
                self.out(pc);
            }
            Class::RetUndef => {
                let pc = self.k32(i.pc as i64);
                self.out(pc);
            }
            // A miss left to the interpreter is a guess that it is not taken (`plan::cold`): the
            // JIT counts the exits, and compiles the miss once they are too many.
            Class::Exit if i.guess => self.guess_failed(i.pc, Vec::new()),
            Class::Exit => self.exit(i.pc, false),
        }
    }

    fn int_op(&mut self, i: &Ins, op: WOp, rhs: Rhs) {
        let x = self.w(i.b());
        let y = match rhs {
            Rhs::Reg => self.w(i.c()),
            Rhs::Imm => self.b.ins().iconst(I32, opcode::sc(i.w) as i64),
            Rhs::K => unreachable!("no int32 opcode takes a constant"),
        };
        let (rep, r) = match op {
            WOp::AddChecked | WOp::SubChecked => {
                let (r, of) = if op == WOp::AddChecked { self.b.ins().sadd_overflow(x, y) } else { self.b.ins().ssub_overflow(x, y) };
                // The interpreter reports it.
                self.exit_if(of, i.pc, false);
                (Rep::Int, r)
            }
            WOp::AddWrap => (Rep::Int, self.b.ins().iadd(x, y)),
            WOp::SubWrap => (Rep::Int, self.b.ins().isub(x, y)),
            WOp::MulWrap => (Rep::Int, self.mul_wrap(x, y)),
            WOp::Div => {
                let fx = self.b.ins().fcvt_from_sint(F64, x);
                let fy = self.b.ins().fcvt_from_sint(F64, y);
                (Rep::Float, self.b.ins().fdiv(fx, fy))
            }
            WOp::UShr => {
                // The shift count is taken mod 32, like `wrapping_shr`.
                let r = self.b.ins().ushr(x, y);
                (Rep::Float, self.b.ins().fcvt_from_uint(F64, r))
            }
            WOp::And => (Rep::Int, self.b.ins().band(x, y)),
            WOp::Or => (Rep::Int, self.b.ins().bor(x, y)),
            WOp::Xor => (Rep::Int, self.b.ins().bxor(x, y)),
            WOp::Shl => (Rep::Int, self.b.ins().ishl(x, y)),
            WOp::Shr => (Rep::Int, self.b.ins().sshr(x, y)),
        };
        self.set(i.a(), rep, r);
    }

    /// `mul_wrap`: an exact product (within 2^53) wraps to its low 32 bits; the rest is the
    /// interpreter's function.
    fn mul_wrap(&mut self, x: ir::Value, y: ir::Value) -> ir::Value {
        let xl = self.b.ins().sextend(I64, x);
        let yl = self.b.ins().sextend(I64, y);
        let p = self.b.ins().imul(xl, yl);
        // |p| <= 2^53, as one unsigned compare.
        let t = self.b.ins().iadd_imm_s(p, 1 << 53);
        let exact = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, t, 1 << 54);
        let (fast, slow, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let res = self.b.append_block_param(join, I32);
        self.b.ins().brif(exact, fast, &[], slow, &[]);
        self.b.switch_to_block(fast);
        let r = self.b.ins().ireduce(I32, p);
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(slow);
        let r = self.call_fn(self.fns.mul_wrap, &[I32, I32], Some(I32), &[x, y]).unwrap();
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(join);
        res
    }

    /// ToInt32 of a double (`number::to_int32`), inline: below 2^63 in magnitude the truncation to
    /// an i64 is exact and its low 32 bits are the answer (NaN truncates to 0, as ToInt32 has it);
    /// a truncation that saturated (the infinities, the magnitudes past it) goes to the VM's
    /// function, cold.
    fn to_int32(&mut self, x: ir::Value) -> ir::Value {
        let n = self.b.ins().fcvt_to_sint_sat(I64, x);
        // `i64::MAX` and `i64::MIN` (saturated, or -2^63 itself): `n - i64::MAX` is 0 or 1.
        let t = self.b.ins().iadd_imm_s(n, -i64::MAX);
        let sat = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, t, 1);
        let (slow, join) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let res = self.b.append_block_param(join, I32);
        let low = self.b.ins().ireduce(I32, n);
        self.b.ins().brif(sat, slow, &[], join, &[low.into()]);
        self.b.switch_to_block(slow);
        let r = self.call_fn(self.fns.to_int32, &[F64], Some(I32), &[x]).unwrap();
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(join);
        res
    }

    /// `ToF64 A B`: a typed operand converts; a boxed number converts; anything else goes
    /// through the gate's handler (ToNumber, which may run the program's `valueOf`).
    fn to_f64(&mut self, i: &Ins) -> ir::Value {
        let r = i.b();
        match self.reps[r] {
            Rep::Float => self.b.use_var(self.vf[r]),
            Rep::Int => {
                let x = self.b.use_var(self.vi[r]);
                self.b.ins().fcvt_from_sint(F64, x)
            }
            _ => {
                let v = self.bits(r);
                let (dbl, other, int, slow, join) =
                    (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
                self.b.set_cold_block(slow);
                let res = self.b.append_block_param(join, F64);
                let is_double = self.is_double(v);
                self.b.ins().brif(is_double, dbl, &[], other, &[]);
                self.b.switch_to_block(dbl);
                let f = self.b.ins().bitcast(F64, MemFlagsData::new(), v);
                self.b.ins().jump(join, &[f.into()]);
                self.b.switch_to_block(other);
                let is_int = self.is_int(v);
                self.b.ins().brif(is_int, int, &[], slow, &[]);
                self.b.switch_to_block(int);
                let x = self.b.ins().ireduce(I32, v);
                let f = self.b.ins().fcvt_from_sint(F64, x);
                self.b.ins().jump(join, &[f.into()]);
                self.b.switch_to_block(slow);
                let saved = self.reps.clone();
                self.step_vm(i);
                let a = self.load_slot(i.a());
                let f = self.b.ins().bitcast(F64, MemFlagsData::new(), a);
                self.b.ins().jump(join, &[f.into()]);
                self.reps = saved;
                self.b.switch_to_block(join);
                res
            }
        }
    }

    /// `ToI32 A B`: `int32`. A double goes through ToInt32 (the VM's `to_int32`); a boxed
    /// operand that is not a number goes through the gate's handler.
    fn to_i32(&mut self, i: &Ins) -> ir::Value {
        let r = i.b();
        match self.reps[r] {
            Rep::Int => self.b.use_var(self.vi[r]),
            Rep::Float => {
                let x = self.b.use_var(self.vf[r]);
                self.to_int32(x)
            }
            _ => {
                let v = self.bits(r);
                let (int, other, dbl, slow, join) =
                    (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
                self.b.set_cold_block(slow);
                let res = self.b.append_block_param(join, I32);
                let is_int = self.is_int(v);
                self.b.ins().brif(is_int, int, &[], other, &[]);
                self.b.switch_to_block(int);
                let x = self.b.ins().ireduce(I32, v);
                self.b.ins().jump(join, &[x.into()]);
                self.b.switch_to_block(other);
                let is_double = self.is_double(v);
                self.b.ins().brif(is_double, dbl, &[], slow, &[]);
                self.b.switch_to_block(dbl);
                let f = self.b.ins().bitcast(F64, MemFlagsData::new(), v);
                let x = self.to_int32(f);
                self.b.ins().jump(join, &[x.into()]);
                self.b.switch_to_block(slow);
                let saved = self.reps.clone();
                self.step_vm(i);
                let a = self.load_slot(i.a());
                let x = self.b.ins().ireduce(I32, a);
                self.b.ins().jump(join, &[x.into()]);
                self.reps = saved;
                self.b.switch_to_block(join);
                res
            }
        }
    }

    /// ToBoolean of R[A], as an `i8`.
    fn truthy(&mut self, r: usize) -> ir::Value {
        match self.reps[r] {
            Rep::Int => {
                let x = self.b.use_var(self.vi[r]);
                self.b.ins().icmp_imm_s(IntCC::NotEqual, x, 0)
            }
            Rep::Float => {
                let x = self.b.use_var(self.vf[r]);
                let zero = self.b.ins().f64const(0.0);
                self.b.ins().fcmp(FloatCC::OrderedNotEqual, x, zero)
            }
            _ => {
                let v = self.bits(r);
                let (fast, slow, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
                let res = self.b.append_block_param(join, I8);
                let t = self.b.ins().icmp_imm_u(IntCC::Equal, v, Value::TRUE.bits() as i64);
                let f = self.b.ins().icmp_imm_u(IntCC::Equal, v, Value::FALSE.bits() as i64);
                let boolean = self.b.ins().bor(t, f);
                let (objb, nilb) = (self.b.create_block(), self.b.create_block());
                self.b.ins().brif(boolean, fast, &[], objb, &[]);
                self.b.switch_to_block(fast);
                self.b.ins().jump(join, &[t.into()]);
                // An object is true, undefined and null are false; a number, a string, a BigInt
                // are the VM's to say.
                self.b.switch_to_block(objb);
                let obj = self.is_object(v);
                let yes = self.b.ins().iconst(I8, 1);
                self.b.ins().brif(obj, join, &[yes.into()], nilb, &[]);
                self.b.switch_to_block(nilb);
                let u = self.b.ins().icmp_imm_u(IntCC::Equal, v, Value::UNDEFINED.bits() as i64);
                let n = self.b.ins().icmp_imm_u(IntCC::Equal, v, Value::NULL.bits() as i64);
                let nil = self.b.ins().bor(u, n);
                let no = self.b.ins().iconst(I8, 0);
                self.b.ins().brif(nil, join, &[no.into()], slow, &[]);
                self.b.switch_to_block(slow);
                let r = self.call_fn(vmj::truthy as *const () as usize, &[I64], Some(I32), &[v]).unwrap();
                let r = self.b.ins().icmp_imm_u(IntCC::NotEqual, r, 0);
                self.b.ins().jump(join, &[r.into()]);
                self.b.switch_to_block(join);
                res
            }
        }
    }

    /// Whether `typeof R[r]` is `TYPEOF_NAMES[t]` (`interp::type_is`), as an `i8`: a test of the
    /// tag; for "object" and "function", of an object's kind too (a function, or a proxy of one,
    /// is callable). A compiled number is a number.
    fn type_is(&mut self, r: usize, t: u32) -> ir::Value {
        if matches!(self.reps[r], Rep::Int | Rep::Float) {
            return self.b.ins().iconst(I8, (t == TYPEOF_NUMBER) as i64);
        }
        let v = self.bits(r);
        match t {
            TYPEOF_NUMBER => {
                let d = self.is_double(v);
                let n = self.is_int(v);
                self.b.ins().bor(d, n)
            }
            TYPEOF_UNDEFINED => self.b.ins().icmp_imm_u(IntCC::Equal, v, Value::UNDEFINED.bits() as i64),
            // `false` and `true` differ in the low bit only.
            TYPEOF_BOOLEAN => {
                let x = self.b.ins().bor_imm_s(v, 1);
                self.b.ins().icmp_imm_u(IntCC::Equal, x, Value::TRUE.bits() as i64)
            }
            TYPEOF_STRING | TYPEOF_SYMBOL | TYPEOF_BIGINT => {
                let tag = self.b.ins().ushr_imm_u(v, 48);
                let want = match t {
                    TYPEOF_STRING => layout::STRING_TAG,
                    TYPEOF_SYMBOL => layout::SYMBOL_TAG,
                    _ => layout::BIGINT_TAG,
                };
                self.b.ins().icmp_imm_u(IntCC::Equal, tag, want as i64)
            }
            TYPEOF_OBJECT | TYPEOF_FUNCTION => {
                let (objb, join) = (self.b.create_block(), self.b.create_block());
                let res = self.b.append_block_param(join, I8);
                let obj = self.is_object(v);
                // No object: `null` is an "object", nothing else is either.
                let other = if t == TYPEOF_OBJECT {
                    self.b.ins().icmp_imm_u(IntCC::Equal, v, Value::NULL.bits() as i64)
                } else {
                    self.b.ins().iconst(I8, 0)
                };
                self.b.ins().brif(obj, objb, &[], join, &[other.into()]);
                self.b.switch_to_block(objb);
                let xp = self.ptr(v);
                let kind = self.b.ins().uload8(I32, mem(), xp, layout::KIND);
                let a = self.b.ins().uload8(I32, mem(), xp, layout::HDR_A);
                let is = |g: &mut Self, k: u8| g.b.ins().icmp_imm_u(IntCC::Equal, kind, k as i64);
                let (c, n, bd, px) = (is(self, kinds::CLOSURE), is(self, kinds::NATIVE), is(self, kinds::BOUND), is(self, kinds::PROXY));
                let target = self.b.ins().icmp_imm_u(IntCC::NotEqual, a, 0);
                let px = self.b.ins().band(px, target);
                let f = self.b.ins().bor(c, n);
                let f = self.b.ins().bor(f, bd);
                let callable = self.b.ins().bor(f, px);
                let r = if t == TYPEOF_FUNCTION { callable } else { self.b.ins().bxor_imm_s(callable, 1) };
                self.b.ins().jump(join, &[r.into()]);
                self.b.switch_to_block(join);
                res
            }
            _ => self.b.ins().iconst(I8, 0),
        }
    }

    /// `strict_eq(R[A], R[B] or K[B])`, as an `i8`.
    fn strict_eq(&mut self, i: &Ins, k: bool) -> ir::Value {
        let (a, b) = (i.a(), i.b());
        let num = |r: Rep| matches!(r, Rep::Int | Rep::Float);
        let ka = self.reps[a];
        if k {
            let kv = self.p.k[b];
            // A constant that is no number, no string and no BigInt is equal to the same bits only.
            if kv.to_f64().is_none() && !kv.is_string() && !kv.is_bigint() {
                if num(ka) {
                    return self.b.ins().iconst(I8, 0);
                }
                let x = self.bits(a);
                return self.b.ins().icmp_imm_u(IntCC::Equal, x, kv.bits() as i64);
            }
            if let (Some(f), true) = (kv.to_f64(), num(ka)) {
                let x = if ka == Rep::Int {
                    let x = self.b.use_var(self.vi[a]);
                    self.b.ins().fcvt_from_sint(F64, x)
                } else {
                    self.b.use_var(self.vf[a])
                };
                let y = self.b.ins().f64const(f);
                return self.b.ins().fcmp(FloatCC::Equal, x, y);
            }
            let x = self.bits(a);
            let y = self.k64(kv.bits());
            // A number against any value: inline as two values are (an int32's bits, a double's
            // compare), the VM's function only for what is neither a number nor an object (a
            // `case 5:` on a dynamic discriminant).
            if kv.to_f64().is_some() {
                return self.strict_eq_values(x, y);
            }
            let r = self.call_fn(vmj::strict_eq as *const () as usize, &[I64, I64], Some(I32), &[x, y]).unwrap();
            return self.b.ins().icmp_imm_u(IntCC::NotEqual, r, 0);
        }
        let kb = self.reps[b];
        if num(ka) && num(kb) {
            if ka == Rep::Int && kb == Rep::Int {
                let (x, y) = (self.b.use_var(self.vi[a]), self.b.use_var(self.vi[b]));
                return self.b.ins().icmp(IntCC::Equal, x, y);
            }
            let f = |s: &mut Self, r: usize| {
                if s.reps[r] == Rep::Int {
                    let x = s.b.use_var(s.vi[r]);
                    s.b.ins().fcvt_from_sint(F64, x)
                } else {
                    s.b.use_var(s.vf[r])
                }
            };
            let (x, y) = (f(self, a), f(self, b));
            return self.b.ins().fcmp(FloatCC::Equal, x, y);
        }
        let x = self.bits(a);
        let y = self.bits(b);
        self.strict_eq_values(x, y)
    }

    /// `strict_eq` of two values as bits: two int32s by their bits, two numbers as doubles, an
    /// object and anything by their bits (it is equal to itself alone), anything else (a string,
    /// a BigInt, a primitive) the VM's function.
    fn strict_eq_values(&mut self, x: ir::Value, y: ir::Value) -> ir::Value {
        let (ints, dbl, other, same, slow, join) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let res = self.b.append_block_param(join, I8);
        let both = self.b.ins().band(x, y);
        let both = self.is_int(both);
        self.b.ins().brif(both, ints, &[], dbl, &[]);
        self.b.switch_to_block(ints);
        let t = self.b.ins().icmp(IntCC::Equal, x, y);
        self.b.ins().jump(join, &[t.into()]);
        self.b.switch_to_block(dbl);
        let fx = self.number_or(x, other);
        let fy = self.number_or(y, other);
        let t = self.b.ins().fcmp(FloatCC::Equal, fx, fy);
        self.b.ins().jump(join, &[t.into()]);
        self.b.switch_to_block(other);
        let ox = self.is_object(x);
        let oy = self.is_object(y);
        let obj = self.b.ins().bor(ox, oy);
        self.b.ins().brif(obj, same, &[], slow, &[]);
        self.b.switch_to_block(same);
        let t = self.b.ins().icmp(IntCC::Equal, x, y);
        self.b.ins().jump(join, &[t.into()]);
        self.b.switch_to_block(slow);
        let r = self.call_fn(vmj::strict_eq as *const () as usize, &[I64, I64], Some(I32), &[x, y]).unwrap();
        let t = self.b.ins().icmp_imm_u(IntCC::NotEqual, r, 0);
        self.b.ins().jump(join, &[t.into()]);
        self.b.switch_to_block(join);
        res
    }

    /// `NewEnd A C`: the object a constructor returned (R[A]) replaces the one `New` made (R[C]).
    fn new_end(&mut self, i: &Ins) {
        let (a, c) = (i.a(), i.c());
        self.spill(c);
        let v = self.bits(a);
        let obj = self.is_object(v);
        let (moved, done) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(obj, moved, &[], done, &[]);
        self.b.switch_to_block(moved);
        // The count moves from R[A] to R[C].
        let undef = self.k64(Value::UNDEFINED.bits());
        self.b.ins().store(mem(), undef, self.base, (8 * a) as i32);
        self.set_frame(c, v);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
        self.reps[a] = Rep::Frame;
        self.reps[c] = Rep::Frame;
    }

    /// `v` as an int32 when it is a number (an int32 as it is, a double through ToInt32), else on
    /// to `slow`.
    pub(super) fn int32_or(&mut self, v: ir::Value, slow: Block) -> ir::Value {
        let (int, other, dbl, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let res = self.b.append_block_param(join, I32);
        let is_int = self.is_int(v);
        self.b.ins().brif(is_int, int, &[], other, &[]);
        self.b.switch_to_block(int);
        let n = self.b.ins().ireduce(I32, v);
        self.b.ins().jump(join, &[n.into()]);
        self.b.switch_to_block(other);
        let is_double = self.is_double(v);
        self.b.ins().brif(is_double, dbl, &[], slow, &[]);
        self.b.switch_to_block(dbl);
        let f = self.b.ins().bitcast(F64, MemFlagsData::new(), v);
        let n = self.to_int32(f);
        self.b.ins().jump(join, &[n.into()]);
        self.b.switch_to_block(join);
        res
    }

    /// `BitAnd` / `BitOr` / `BitXor` / `Shl` / `Shr` / `UShr` on any values (a step to the plan:
    /// the registers are the frame's before and after): two numbers inline (each ToInt32, the
    /// result an int32; `>>>` a result past `i32::MAX` is a double, the handler's), anything else
    /// (a BigInt, a `valueOf`) the handler.
    fn bit_op(&mut self, i: &Ins) {
        let e = plan::effects(i.w);
        self.spill_for(&e);
        let x = self.peek_bits(i.b());
        let y = self.peek_bits(i.c());
        let (slow, done) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let xi = self.int32_or(x, slow);
        let yi = self.int32_or(y, slow);
        let r = match i.op() {
            Op::BitAnd => self.b.ins().band(xi, yi),
            Op::BitOr => self.b.ins().bor(xi, yi),
            Op::BitXor => self.b.ins().bxor(xi, yi),
            Op::Shl => self.b.ins().ishl(xi, yi),
            Op::Shr => self.b.ins().sshr(xi, yi),
            _ => self.b.ins().ushr(xi, yi),
        };
        if i.op() == Op::UShr {
            let big = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, r, 0);
            let fits = self.b.create_block();
            self.b.ins().brif(big, slow, &[], fits, &[]);
            self.b.switch_to_block(fits);
        }
        let v = self.box_int(r);
        let before = self.reps.clone();
        self.set_frame(i.a(), v);
        self.reps = before;
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(slow);
        self.step_call(i);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
        self.vm_wrote(&e);
    }

    /// Any other instruction: through its handler, then on to where the handler went.
    fn step(&mut self, i: &Ins, edges: &Edges) {
        if i.op() == Op::IterNext && i.target.is_some() {
            return self.iter_next(i, edges);
        }
        if i.op() == Op::IterInit {
            return self.iter_init(i);
        }
        if i.op() == Op::GuardGetter && i.target.is_some() {
            return self.guard_getter(i, edges);
        }
        if matches!(i.op(), Op::BitAnd | Op::BitOr | Op::BitXor | Op::Shl | Op::Shr | Op::UShr) {
            return self.bit_op(i);
        }
        if i.op() == Op::DefField {
            return self.def_field(i);
        }
        if i.op() == Op::InitFields {
            return self.init_fields(i);
        }
        if i.op() == Op::NewCell {
            // The cell from the VM's allocator by a plain call: nothing of the frame is read.
            // Its register is the frame's before and after, as a step's write is.
            let e = plan::effects(i.w);
            self.spill_for(&e);
            let kind = self.k64(i.b() as u64);
            let v = self.call_fn(vmj::new_cell as *const () as usize, &[I64], Some(I64), &[kind]).unwrap();
            self.set_frame(i.a(), v);
            return self.vm_wrote(&e);
        }
        let r = self.step_vm(i);
        // A handler goes on to the next instruction, or to its jump's target when it has one.
        if i.target.is_some() {
            self.init = edges.0.init.clone();
            self.some = edges.0.some.clone();
            let (fall, taken) = self.succs();
            let (fb, tb) = (self.b.create_block(), self.b.create_block());
            let at_next = self.b.ins().icmp_imm_u(IntCC::Equal, r, i.next() as i64);
            self.b.ins().brif(at_next, fb, &[], tb, &[]);
            self.b.switch_to_block(fb);
            self.goto(fall);
            self.b.switch_to_block(tb);
            self.goto(taken);
        }
    }
}

/// `TSUN_DERE_RAW=0`: a host function a module imports is called by its fast entry even when it has
/// a raw entry (the boxed call, for a comparison). Read once.
fn raw_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var("TSUN_DERE_RAW").as_deref() == Ok("0"))
}

/// Each direct call's `Site` of the plan of `p`, its cache empty, or never filled when its callee
/// is known; they live as long as the code (a compiled function is never freed).
fn call_sites(p: &Proto, plan: &Plan) -> HashMap<usize, *mut vmj::Site> {
    plan.direct
        .iter()
        .map(|(&pc, d)| {
            let seen = if d.callee.is_some_and(|f| static_entry(p, f).is_some()) { vmj::SITE_NEVER } else { vmj::SITE_EMPTY };
            let site = Box::leak(Box::new(vmj::Site { seen, nargs: plan::call_args(p.code[pc], p) }));
            (pc, site as *mut vmj::Site)
        })
        .collect()
}

/// Each field group's `vmj::FieldGroup` of `plan`, which lives as long as the code.
fn field_groups(plan: &Plan) -> Vec<*mut vmj::FieldGroup> {
    plan.groups.iter().map(|fs| vmj::field_group(&fs.iter().map(|f| vmj::GroupField { slot: f.slot, atom: f.atom, kind: f.kind }).collect::<Vec<_>>())).collect()
}

/// The registers above its base the code of `plan` (of `p`) may write when it calls its callees'
/// compiled code itself: its own; a frame of any size above them at each call made there (the
/// callee, the links, `this`, the arguments, and its 256 registers at most); and an inlined body's
/// frame above them (`inline.rs`, its callee slot and links first) with what that one needs.
fn room(plan: &Plan, p: &Proto) -> usize {
    let nregs = plan.entry.rep.len();
    let mut top = nregs;
    if let Some(most) = plan.direct.keys().map(|&pc| plan::call_args(p.code[pc], p)).max() {
        top = nregs + 4 + most + 3 + 256;
    }
    for site in plan.inlines.values() {
        for body in &site.bodies {
            // SAFETY: a function some closure had, which lives as long as its module.
            top = top.max(nregs + 3 + room(&body.plan, unsafe { &*body.proto }));
        }
    }
    top
}

/// How a direct call enters a typed function whose code is known when its caller is compiled: the
/// function itself (a recursion: its own code), or compiled code at an address.
#[derive(Clone, Copy)]
enum StaticEntry {
    Itself,
    At(usize),
}

/// The code a direct call from `p` of the typed function `f` enters, when known now: `p`'s own, or
/// `f`'s once it was compiled. Else the call tests its callee against the site's last.
fn static_entry(p: &Proto, f: *mut Proto) -> Option<StaticEntry> {
    if core::ptr::eq(p, f) {
        return Some(StaticEntry::Itself);
    }
    // SAFETY: a function of the module, which lives as long as `p`.
    match vmj::compiled(unsafe { &*f }) {
        (true, Some(e)) => Some(StaticEntry::At(e as usize)),
        _ => None,
    }
}

// `continue_in` and `I16` are kept for the paths that grow here.
#[allow(dead_code)]
fn _unused(g: &mut Gen) {
    g.continue_in();
    let _ = I16;
}
