//! Code generation: a [`Plan`] into Cranelift IR, one Cranelift block per plan block.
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

use crate::plan::{self, AOp, Cc, Class, Direct, Effects, FOp, Ins, Intrinsic, Jcc, Kind, MathFn, NativeCall, Plan, Rep, Rhs, State, WOp};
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
    /// This function's own code, for a direct call of itself (a typed function's recursion).
    self_ref: Option<ir::FuncRef>,
    /// The bits of the double constant a `Float` register holds, written in the plan block being
    /// generated (`bits`).
    konst: Vec<Option<u64>>,
}

/// Frame slots and heap cells: aligned, and never a trap.
fn mem() -> MemFlagsData {
    MemFlagsData::trusted()
}

/// Words of the code (an inline cache: a pointer at a 4-byte boundary) and typed array data.
fn raw() -> MemFlagsData {
    MemFlagsData::new().with_notrap()
}

impl<'a> Gen<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(mut b: FunctionBuilder<'a>, p: &'a Proto, plan: &'a Plan, fns: Fns, fuel: Option<Fuel>, call_conv: CallConv, self_ref: Option<ir::FuncRef>, module: &'a mut cranelift_jit::JITModule) -> Gen<'a> {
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
        // Each call's `Site`, its cache empty, or never filled when its callee is known; they live
        // as long as the code (a compiled function is never freed).
        let sites = plan
            .direct
            .iter()
            .map(|(&pc, d)| {
                let seen = if d.callee.is_some_and(|f| static_entry(p, f).is_some()) { vmj::SITE_NEVER } else { vmj::SITE_EMPTY };
                let site = Box::leak(Box::new(vmj::Site { seen, nargs: plan::call_args(p.code[pc], p) }));
                (pc, site as *mut vmj::Site)
            })
            .collect();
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
            self_ref,
            konst: vec![None; n],
        }
    }

    pub fn run(mut self, config: TargetFrontendConfig) {
        self.b.switch_to_block(self.entry);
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
        if !self.plan.direct.is_empty() {
            let most = self.plan.direct.keys().map(|&pc| plan::call_args(self.p.code[pc], self.p)).max().unwrap_or(0);
            let sp = self.b.ins().get_stack_pointer(I64);
            let at = self.k64(vmj::stack_limit_at() as u64);
            let limit = self.b.ins().load(I64, mem(), at, 0);
            let limit = self.b.ins().iadd_imm_s(limit, vmj::STACK_RESERVE as i64);
            let low = self.b.ins().icmp(IntCC::UnsignedLessThan, sp, limit);
            let end = self.b.ins().load(I64, mem(), self.vm, layout::VM_STACK_END);
            let top = self.b.ins().iadd_imm_s(self.base, 8 * (self.reps.len() + 4 + most + 3 + 256) as i64);
            let full = self.b.ins().icmp(IntCC::UnsignedGreaterThan, top, end);
            let no = self.b.ins().bor(low, full);
            let (out, cont) = (self.b.create_block(), self.b.create_block());
            self.b.set_cold_block(out);
            self.b.ins().brif(no, out, &[], cont, &[]);
            self.b.switch_to_block(out);
            let leave = self.k32(tsundere_core::object::JIT_LEAVE as i64);
            self.b.ins().return_(&[leave]);
            self.b.switch_to_block(cont);
        }
        // The typed arrays of the registers that hold the same value throughout, tested once.
        for &r in &self.plan.invariant {
            self.facts[r] = Some(self.typed_fact(r));
        }
        self.coerce(0);
        self.b.ins().jump(start, &[]);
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
        self.fill_ret_block();
        self.b.seal_all_blocks();
        self.b.finalize(config);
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
        let inst = self.b.ins().call(fref, args);
        self.b.inst_results(inst).first().copied()
    }

    // ---------------------------------------------------------------------------------------------
    // Registers

    fn load_slot(&mut self, r: usize) -> ir::Value {
        self.b.ins().load(I64, mem(), self.base, (8 * r) as i32)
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
            Rep::Loaded | Rep::Boxed => self.b.use_var(self.vb[r]),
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
            Rep::Boxed | Rep::Loaded => self.vb[r],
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
        let heap = self.is_heap(v);
        let (rel, cont) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(heap, rel, &[], cont, &[]);
        self.b.switch_to_block(rel);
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

    /// `set(base + r, v)`: the frame slot takes `v`, which has its count.
    fn set_frame(&mut self, r: usize, v: ir::Value) {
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

    /// Stores a compiled register to the frame (its representation stays: it is still exact).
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
        self.count(if throw { "exit (exception)" } else { "exit" }, pc);
        if !throw || self.handled(pc) {
            // What the interpreter can read from `pc` on (a handler's registers included).
            let live = self.plan.live.get(&pc).copied();
            let regs: Vec<usize> = (0..self.reps.len()).filter(|&r| live.is_none_or(|l| l.has(r))).collect();
            self.spill_many(&regs);
        }
        let r = self.k32(pc as i64 | if throw { JIT_THROW as i64 } else { 0 });
        self.b.ins().return_(&[r]);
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
        let at = crate::count_site(&self.p.name, pc, what, crate::plan::op_name(self.p.code[pc]));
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
        self.count("step", i.pc);
        let e = plan::effects(i.w);
        self.spill_for(&e);
        let f = vmj::STEPS[i.op() as usize].expect("a step of an opcode that has none") as usize;
        let pc = self.code_at(i.pc);
        let (base, vm) = (self.base, self.vm);
        let r = self.call_fn(f, &[I64, I64, I64], Some(I32), &[pc, base, vm]).unwrap();
        let threw = self.b.ins().icmp_imm_u(IntCC::Equal, r, JIT_THROW as i64);
        self.exit_if(threw, i.pc, true);
        self.vm_wrote(&e);
        r
    }

    // ---------------------------------------------------------------------------------------------
    // Instructions

    fn ins(&mut self, i: &Ins, edges: &Edges) {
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
                        self.write_through(a, v, false);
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
                self.write_through(i.a(), v, false);
            }
            Class::LoadPrim => {
                let v = self.k64(Value::prim(i.b() as u32).bits());
                self.set(i.a(), Rep::Boxed, v);
            }
            Class::GetMod => {
                let addr = self.k64(unsafe { self.slots.add(opcode::bx(i.w)) } as u64);
                let v = self.b.ins().load(I64, mem(), addr, 0);
                self.write_through(i.a(), v, false);
            }
            Class::SetMod => {
                let v = self.bits(i.a());
                self.incref_if_heap(v);
                let addr = self.k64(unsafe { self.slots.add(opcode::bx(i.w)) } as u64);
                self.set_at(addr, 0, v);
            }
            Class::GetUp | Class::SetUp => {
                // The running closure's captured cell B.
                let cl = self.b.ins().load(I64, mem(), self.base, -24);
                let cl = self.ptr(cl);
                let cell = self.b.ins().load(I64, mem(), cl, layout::UPVALUES + 8 * i.b() as i32);
                let cell = self.ptr(cell);
                if i.class == Class::GetUp {
                    let v = self.b.ins().load(I64, mem(), cell, layout::CELL_VALUE);
                    self.write_through(i.a(), v, false);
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
                self.write_through(i.a(), v, false);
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
            Class::Step => self.step(i, edges),
            Class::Ret | Class::RetUndef if self.plan.own_ret => self.ret_done(i),
            Class::Ret => {
                let a = i.a();
                if !self.reps[a].in_frame() {
                    // Only the result: `op_ret` reads nothing else and releases the window.
                    let v = self.bits(a);
                    self.set_frame(a, v);
                }
                let pc = self.k32(i.pc as i64);
                self.b.ins().return_(&[pc]);
            }
            Class::RetUndef => {
                let pc = self.k32(i.pc as i64);
                self.b.ins().return_(&[pc]);
            }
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
                self.b.ins().brif(boolean, fast, &[], slow, &[]);
                self.b.switch_to_block(fast);
                self.b.ins().jump(join, &[t.into()]);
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
        let r = self.call_fn(vmj::strict_eq as *const () as usize, &[I64, I64], Some(I32), &[x, y]).unwrap();
        self.b.ins().icmp_imm_u(IntCC::NotEqual, r, 0)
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

    // ---------------------------------------------------------------------------------------------
    // Properties

    /// The receiver's shape against the cache at word `at` of the instruction at `pcp`: an `i8`,
    /// the receiver being an object (`xp` its cell).
    fn same_shape(&mut self, xp: ir::Value, pcp: ir::Value, at: i32) -> ir::Value {
        let shape = self.b.ins().load(I64, mem(), xp, layout::SHAPE);
        let cached = self.b.ins().load(I64, raw(), pcp, 4 * at);
        self.b.ins().icmp(IntCC::Equal, shape, cached)
    }

    /// The opcode byte of the instruction at `pcp` (as it is now: a site rewrites itself) and its
    /// word.
    fn word_at(&mut self, pcp: ir::Value) -> (ir::Value, ir::Value) {
        let w = self.b.ins().load(I32, raw(), pcp, 0);
        let op = self.b.ins().band_imm_u(w, 0xff);
        (w, op)
    }

    /// The address of inline slot C (`w >> 24`, as the site has it now) of the object at `xp`.
    fn slot_c(&mut self, xp: ir::Value, w: ir::Value, base: i32) -> ir::Value {
        let c = self.b.ins().ushr_imm_u(w, 24);
        let c = self.b.ins().uextend(I64, c);
        let off = self.b.ins().ishl_imm_u(c, 3);
        let at = self.b.ins().iadd(xp, off);
        self.b.ins().iadd_imm_s(at, base as i64)
    }

    /// `GetProp*`: an own inline slot, an own slot of the overflow array and a slot up the chain
    /// inline (the cached forms `GetPropOwn`, `GetPropExtra`, `GetPropProto`), anything else
    /// through `vmj::get_prop`.
    ///
    /// Each test is its own branch (the shape, then the form): a compare joined to another by
    /// `band` is a flag made into a byte first, three instructions more on every read.
    fn get_prop(&mut self, i: &Ins) {
        let x = self.bits(i.b());
        let pcp = self.code_at(i.pc);
        let (w, op) = self.word_at(pcp);
        let (objb, sameb, own, chain, slow, hit, join) = (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
        );
        let got = self.b.append_block_param(hit, I64);
        let v = self.b.append_block_param(join, I64);
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], slow, &[]);

        // Every cached form this reads inline is proved by the receiver's shape.
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let same = self.same_shape(xp, pcp, 2);
        self.b.ins().brif(same, sameb, &[], slow, &[]);
        self.b.switch_to_block(sameb);
        let is_own = self.b.ins().icmp_imm_u(IntCC::Equal, op, Op::GetPropOwn as i64);
        let next = self.b.create_block();
        self.b.ins().brif(is_own, own, &[], next, &[]);
        self.b.switch_to_block(next);
        let is_proto = self.b.ins().icmp_imm_u(IntCC::Equal, op, Op::GetPropProto as i64);
        let (protob, next2) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(is_proto, protob, &[], next2, &[]);
        self.b.switch_to_block(protob);
        let epoch = self.b.ins().load(I32, raw(), pcp, 4 * (opcode::len(Op::GetProp) as i32 - 1));
        let now = self.k64(vmj::proto_epoch() as u64);
        let now = self.b.ins().load(I32, mem(), now, 0);
        let fresh = self.b.ins().icmp(IntCC::Equal, epoch, now);
        self.b.ins().brif(fresh, chain, &[], slow, &[]);
        // An own property past the inline slots (a function's, a class's static method:
        // `Mat4.compose`), after the commoner forms.
        self.b.switch_to_block(next2);
        let is_extra = self.b.ins().icmp_imm_u(IntCC::Equal, op, Op::GetPropExtra as i64);
        let extrab = self.b.create_block();
        self.b.ins().brif(is_extra, extrab, &[], slow, &[]);
        self.b.switch_to_block(extrab);
        let extra = self.b.ins().load(I64, mem(), xp, layout::EXTRA);
        let at = self.slot_c(extra, w, 0);
        let r = self.b.ins().load(I64, mem(), at, 0);
        self.b.ins().jump(hit, &[r.into()]);

        self.b.switch_to_block(own);
        let at = self.slot_c(xp, w, layout::INLINE);
        let r = self.b.ins().load(I64, mem(), at, 0);
        self.b.ins().jump(hit, &[r.into()]);

        self.b.switch_to_block(chain);
        let at = self.b.ins().load(I64, raw(), pcp, 16);
        let r = self.b.ins().load(I64, mem(), at, 0);
        self.b.ins().jump(hit, &[r.into()]);

        // A value read inline gets its count here; the VM's comes with one.
        self.b.switch_to_block(hit);
        self.incref_if_heap(got);
        self.b.ins().jump(join, &[got.into()]);

        self.b.switch_to_block(slow);
        let (vm, base) = (self.vm, self.base);
        self.count("property read through the VM", i.pc);
        let r = self.call_fn(vmj::get_prop as *const () as usize, &[I64, I64, I64, I64], Some(I64), &[vm, base, pcp, x]).unwrap();
        self.throw_if_exception(r, i.pc);
        self.leave_if(r, i.pc);
        self.b.ins().jump(join, &[r.into()]);

        self.b.switch_to_block(join);
        self.write_through(i.a(), v, true);
    }

    /// `SetProp*`: an own inline slot inline (`SetPropOwn`), a struct's field (`SetPropNum`), a
    /// property added to a free inline slot (`SetPropAdd`), anything else through `vmj::set_prop`.
    fn set_prop(&mut self, i: &Ins) {
        let x = self.bits(i.a());
        let v = self.bits(i.b());
        let pcp = self.code_at(i.pc);
        let (w, op) = self.word_at(pcp);
        let (objb, sameb, own, slow, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], slow, &[]);

        // Both forms written inline are proved by the receiver's shape; each test its own branch.
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let same = self.same_shape(xp, pcp, 2);
        let addb = self.b.create_block();
        self.b.ins().brif(same, sameb, &[], addb, &[]);

        // An add (`SetPropAdd`, `op_setpropadd`): the receiver's shape is the parent of the one
        // cached, under the prototype epoch the add was proved under; the value goes to the free
        // slot C (nothing to release) and the receiver takes the new shape.
        self.b.switch_to_block(addb);
        let is_add = self.b.ins().icmp_imm_u(IntCC::Equal, op, Op::SetPropAdd as i64);
        let (addshape, addepoch, addhit) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.ins().brif(is_add, addshape, &[], slow, &[]);
        self.b.switch_to_block(addshape);
        let child = self.b.ins().load(I64, raw(), pcp, 8);
        let parent = self.b.ins().load(I64, mem(), child, layout::SHAPE_PARENT);
        let shape = self.b.ins().load(I64, mem(), xp, layout::SHAPE);
        let from = self.b.ins().icmp(IntCC::Equal, shape, parent);
        self.b.ins().brif(from, addepoch, &[], slow, &[]);
        self.b.switch_to_block(addepoch);
        let epoch = self.b.ins().load(I32, raw(), pcp, 4 * (opcode::len(Op::SetProp) as i32 - 1));
        let now = self.k64(vmj::proto_epoch() as u64);
        let now = self.b.ins().load(I32, mem(), now, 0);
        let fresh = self.b.ins().icmp(IntCC::Equal, epoch, now);
        self.b.ins().brif(fresh, addhit, &[], slow, &[]);
        self.b.switch_to_block(addhit);
        self.incref_if_heap(v);
        let at = self.slot_c(xp, w, layout::INLINE);
        self.b.ins().store(mem(), v, at, 0);
        self.b.ins().store(mem(), child, xp, layout::SHAPE);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(sameb);
        let is_own = self.b.ins().icmp_imm_u(IntCC::Equal, op, Op::SetPropOwn as i64);
        let numb = self.b.create_block();
        self.b.ins().brif(is_own, own, &[], numb, &[]);

        self.b.switch_to_block(own);
        self.incref_if_heap(v);
        let at = self.slot_c(xp, w, layout::INLINE);
        self.set_at(at, 0, v);
        self.b.ins().jump(done, &[]);

        // A struct's field (`SetPropNum`): a number stored as the slot's kind (the epoch word: 0
        // `F64`, 1 `I32`), as `structs::value_of_kind` makes it; a double into an `I32` slot and
        // anything but a number through the VM.
        self.b.switch_to_block(numb);
        let is_num = self.b.ins().icmp_imm_u(IntCC::Equal, op, Op::SetPropNum as i64);
        let (numhit, f64slot, i32slot, store) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let stored = self.b.append_block_param(store, I64);
        self.b.ins().brif(is_num, numhit, &[], slow, &[]);
        self.b.switch_to_block(numhit);
        let kind = self.b.ins().load(I32, raw(), pcp, 4 * (opcode::len(Op::SetProp) as i32 - 1));
        let is_i32 = self.b.ins().icmp_imm_u(IntCC::NotEqual, kind, 0);
        let is_int = self.is_int(v);
        self.b.ins().brif(is_i32, i32slot, &[], f64slot, &[]);
        self.b.switch_to_block(i32slot);
        self.b.ins().brif(is_int, store, &[v.into()], slow, &[]);
        self.b.switch_to_block(f64slot);
        let (intv, other) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(is_int, intv, &[], other, &[]);
        self.b.switch_to_block(intv);
        let n = self.b.ins().ireduce(I32, v);
        let f = self.b.ins().fcvt_from_sint(F64, n);
        let f = self.b.ins().bitcast(I64, MemFlagsData::new(), f);
        self.b.ins().jump(store, &[f.into()]);
        self.b.switch_to_block(other);
        let is_double = self.is_double(v);
        self.b.ins().brif(is_double, store, &[v.into()], slow, &[]);
        self.b.switch_to_block(store);
        // Nothing is released: the slot holds a number.
        let at = self.slot_c(xp, w, layout::INLINE);
        self.b.ins().store(mem(), stored, at, 0);
        self.b.ins().jump(done, &[]);

        self.b.switch_to_block(slow);
        let (vm, base) = (self.vm, self.base);
        self.count("property write through the VM", i.pc);
        let r = self.call_fn(vmj::set_prop as *const () as usize, &[I64, I64, I64, I64, I64], Some(I64), &[vm, base, pcp, x, v]).unwrap();
        self.throw_if_exception(r, i.pc);
        self.leave_if(r, i.pc);
        self.b.ins().jump(done, &[]);

        self.b.switch_to_block(done);
    }

    /// The miss edge of a guarded read: R[A] as it was, stored; then the jump target.
    fn miss(&mut self, i: &Ins, edges: &Edges) {
        self.spill(i.a());
        self.reps[i.a()] = Rep::Frame;
        let (_, target) = self.succs();
        self.goto_as(target, edges.1.as_ref().unwrap());
    }

    /// The hit of a guarded read: R[A] = `v` in the kind's representation; then the next block.
    fn hit(&mut self, i: &Ins, kind: Kind, v: ir::Value, edges: &Edges) {
        match kind {
            Kind::F => self.set(i.a(), Rep::Float, v),
            Kind::W => self.set(i.a(), Rep::Int, v),
            Kind::V => self.set(i.a(), Rep::Loaded, v),
        }
        let (fall, _) = self.succs();
        self.goto_as(fall, &edges.0);
    }

    /// R[A] as the VM's handler left it, in the kind's representation (`Frame` before).
    fn reload(&mut self, a: usize, kind: Kind) -> ir::Value {
        let v = self.load_slot(a);
        match kind {
            Kind::F => self.b.ins().bitcast(F64, MemFlagsData::new(), v),
            Kind::W => self.b.ins().ireduce(I32, v),
            Kind::V => v,
        }
    }

    /// A guarded instruction's slow path: its handler, which goes on to the next instruction (a
    /// hit: `then_hit` with R[A] reloaded when it is a read) or to the miss.
    fn guarded_step(&mut self, i: &Ins, read: Option<Kind>, edges: &Edges) {
        let before = self.reps.clone();
        let r = self.step_vm(i);
        let at_next = self.b.ins().icmp_imm_u(IntCC::Equal, r, i.next() as i64);
        let (hitb, missb) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(at_next, hitb, &[], missb, &[]);
        let after = self.reps.clone();
        self.b.switch_to_block(hitb);
        match read {
            Some(kind) => {
                let v = self.reload(i.a(), kind);
                self.reps = before.clone();
                self.hit(i, kind, v, edges);
            }
            None => {
                self.reps = before.clone();
                let (fall, _) = self.succs();
                self.goto_as(fall, &edges.0);
            }
        }
        self.b.switch_to_block(missb);
        self.reps = after;
        let (_, target) = self.succs();
        match read {
            Some(_) => self.goto_as(target, edges.1.as_ref().unwrap()),
            None => self.goto_as(target, &edges.0),
        }
        self.reps = before;
    }

    /// `GetFieldF` / `W` / `V`: the cached shape inline, else the handler (which proves a new
    /// shape and caches it, or takes the miss).
    fn get_field(&mut self, i: &Ins, kind: Kind, edges: &Edges) {
        let x = self.bits(i.b());
        let pcp = self.code_at(i.pc);
        let (objb, hitb, slow) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let same = self.same_shape(xp, pcp, 2);
        let same = self.guard(same);
        let other = self.b.create_block();
        self.b.ins().brif(same, hitb, &[], other, &[]);
        // Another shape of a plain object may be one the handler proves; anything else (an
        // array, a function) misses (`fields.rs`, `prove`).
        self.b.switch_to_block(other);
        let kind_byte = self.b.ins().uload8(I32, mem(), xp, layout::KIND);
        let plain = self.b.ins().icmp_imm_u(IntCC::Equal, kind_byte, kinds::OBJECT as i64);
        let missb = self.b.create_block();
        self.b.ins().brif(plain, slow, &[], missb, &[]);
        self.b.switch_to_block(missb);
        let before = self.reps.clone();
        self.miss(i, edges);
        self.reps = before;

        self.b.switch_to_block(hitb);
        let before = self.reps.clone();
        let v = match kind {
            Kind::F => self.b.ins().load(F64, mem(), xp, layout::INLINE + 8 * i.c() as i32),
            Kind::W => self.b.ins().load(I32, mem(), xp, layout::INLINE + 8 * i.c() as i32),
            Kind::V => {
                // C is the slot the site proved last (`prove_data` rewrites it).
                let (w, _) = self.word_at(pcp);
                let at = self.slot_c(xp, w, layout::INLINE);
                let v = self.b.ins().load(I64, mem(), at, 0);
                self.write_through(i.a(), v, false);
                v
            }
        };
        self.hit(i, kind, v, edges);
        self.reps = before;

        self.b.switch_to_block(slow);
        self.guarded_step(i, Some(kind), edges);
    }

    /// `GetFieldNF` / `GetFieldNW`: the cached shape inline (the slot a double, or an int32 widened),
    /// else the handler (which proves a new shape, or reads and converts the property), whose
    /// double R[A] then holds.
    fn get_field_num(&mut self, i: &Ins, int: bool) {
        let x = self.bits(i.b());
        let pcp = self.code_at(i.pc);
        let (objb, hitb, slow, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let v = self.b.append_block_param(join, F64);
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let same = self.same_shape(xp, pcp, 2);
        let same = self.guard(same);
        self.b.ins().brif(same, hitb, &[], slow, &[]);
        self.b.switch_to_block(hitb);
        let at = layout::INLINE + 8 * i.c() as i32;
        let f = if int {
            let n = self.b.ins().load(I32, mem(), xp, at);
            self.b.ins().fcvt_from_sint(F64, n)
        } else {
            self.b.ins().load(F64, mem(), xp, at)
        };
        self.b.ins().jump(join, &[f.into()]);
        self.b.switch_to_block(slow);
        let before = self.reps.clone();
        self.step_vm(i);
        let f = self.reload(i.a(), Kind::F);
        self.b.ins().jump(join, &[f.into()]);
        self.reps = before;
        self.b.switch_to_block(join);
        self.set(i.a(), Rep::Float, v);
    }

    /// `SetFieldF` / `W`: the cached shape inline, else the handler.
    fn set_field(&mut self, i: &Ins, kind: Kind) {
        let x = self.bits(i.a());
        let v = match kind {
            Kind::F => {
                let f = self.f(i.b());
                self.b.ins().bitcast(I64, MemFlagsData::new(), f)
            }
            _ => {
                let n = self.w(i.b());
                self.box_int(n)
            }
        };
        let pcp = self.code_at(i.pc);
        let (objb, hitb, slow) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let same = self.same_shape(xp, pcp, 2);
        let same = self.guard(same);
        self.b.ins().brif(same, hitb, &[], slow, &[]);

        self.b.switch_to_block(hitb);
        // Nothing is released or counted: both are numbers.
        self.b.ins().store(mem(), v, xp, layout::INLINE + 8 * i.c() as i32);
        let (fall, _) = self.succs();
        self.goto(fall);

        self.b.switch_to_block(slow);
        let edges = (State { rep: self.reps.clone(), init: self.init.clone(), some: self.some.clone() }, None);
        self.guarded_step(i, None, &edges);
    }

    /// The index in R[r] as the guarded element instructions take it (`elements.rs`, `index`):
    /// an int32, or a double that is one; anything else `u32::MAX`, past every length.
    fn index(&mut self, r: usize) -> ir::Value {
        let exact = |s: &mut Self, d: ir::Value| {
            let n = s.b.ins().fcvt_to_sint_sat(I32, d);
            let back = s.b.ins().fcvt_from_sint(F64, n);
            let ok = s.b.ins().fcmp(FloatCC::Equal, back, d);
            (n, ok)
        };
        match self.reps[r] {
            Rep::Int => self.b.use_var(self.vi[r]),
            Rep::Float => {
                let d = self.b.use_var(self.vf[r]);
                let (n, ok) = exact(self, d);
                let none = self.k32(-1);
                self.b.ins().select(ok, n, none)
            }
            _ => {
                let v = self.bits(r);
                let is_int = self.is_int(v);
                let is_double = self.is_double(v);
                let n_int = self.b.ins().ireduce(I32, v);
                let d = self.b.ins().bitcast(F64, MemFlagsData::new(), v);
                let (n_dbl, ok) = exact(self, d);
                let ok = self.b.ins().band(ok, is_double);
                let none = self.k32(-1);
                let n_dbl = self.b.ins().select(ok, n_dbl, none);
                self.b.ins().select(is_int, n_int, n_dbl)
            }
        }
    }

    /// The index in R[r] when it is an int32 value (the untyped element paths' fast test), else
    /// `u32::MAX`.
    fn int_index(&mut self, r: usize) -> ir::Value {
        match self.reps[r] {
            Rep::Int => self.b.use_var(self.vi[r]),
            Rep::Float => self.k32(-1),
            _ => {
                let v = self.bits(r);
                let is_int = self.is_int(v);
                let n = self.b.ins().ireduce(I32, v);
                let none = self.k32(-1);
                self.b.ins().select(is_int, n, none)
            }
        }
    }

    /// Whether `x` is an object whose kind and `hdr.a`, under `mask`, are `want`, and `ix` is below
    /// its length (`len_at`): an `i8`. On a hit, `(cell, the element's address)` are computed in
    /// the block `then` it jumps to.
    fn array_guard(&mut self, x: ir::Value, ix: ir::Value, mask: u16, want: u16, then: Block, miss: Block) -> (ir::Value, ir::Value) {
        let (objb, kindb) = (self.b.create_block(), self.b.create_block());
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], miss, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
        let kind = self.b.ins().band_imm_u(kind, mask as i64);
        let ok = self.b.ins().icmp_imm_u(IntCC::Equal, kind, want as i64);
        let ok = self.guard(ok);
        self.b.ins().brif(ok, kindb, &[], miss, &[]);
        self.b.switch_to_block(kindb);
        let len = self.b.ins().load(I32, mem(), xp, layout::ARRAY_LEN);
        let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, len);
        self.b.ins().brif(inside, then, &[], miss, &[]);
        (xp, len)
    }

    /// The address of element `ix` (an `i32` below the length) of the array at `xp`.
    fn elem_addr(&mut self, xp: ir::Value, ix: ir::Value) -> ir::Value {
        let elems = self.b.ins().load(I64, mem(), xp, layout::ARRAY_ELEMS);
        let ix = self.b.ins().uextend(I64, ix);
        let off = self.b.ins().ishl_imm_u(ix, 3);
        self.b.ins().iadd(elems, off)
    }

    fn kind_word(kind: u8, a: u8) -> u16 {
        u16::from_ne_bytes([kind, a])
    }

    /// `GetElemF` / `W` / `V`: the dense array's kind (any array without holes for `V`) and the
    /// index, exactly the handler's test; a miss is the jump.
    fn get_dense(&mut self, i: &Ins, kind: Kind, edges: &Edges) {
        let x = self.bits(i.b());
        let ix = self.index(i.c());
        let (then, missb) = (self.b.create_block(), self.b.create_block());
        let (mask, want) = match kind {
            Kind::F => (0xffff, Self::kind_word(kinds::ARRAY, kinds::DENSE_F64)),
            Kind::W => (0xffff, Self::kind_word(kinds::ARRAY, kinds::DENSE_I32)),
            Kind::V => (Self::kind_word(0xff, kinds::HOLEY), Self::kind_word(kinds::ARRAY, 0)),
        };
        let (xp, _) = self.array_guard(x, ix, mask, want, then, missb);
        self.b.switch_to_block(then);
        let before = self.reps.clone();
        let at = self.elem_addr(xp, ix);
        let v = match kind {
            Kind::F => self.b.ins().load(F64, mem(), at, 0),
            Kind::W => self.b.ins().load(I32, mem(), at, 0),
            Kind::V => {
                let v = self.b.ins().load(I64, mem(), at, 0);
                self.write_through(i.a(), v, false);
                v
            }
        };
        self.hit(i, kind, v, edges);
        self.reps = before;
        self.b.switch_to_block(missb);
        self.miss(i, edges);
    }

    /// `SetElemF` / `W`: the dense array's kind and the index; a miss is the jump.
    fn set_dense(&mut self, i: &Ins, kind: Kind) {
        let x = self.bits(i.a());
        let ix = self.index(i.b());
        let v = match kind {
            Kind::F => {
                let f = self.f(i.c());
                self.b.ins().bitcast(I64, MemFlagsData::new(), f)
            }
            _ => {
                let n = self.w(i.c());
                self.box_int(n)
            }
        };
        let (then, missb) = (self.b.create_block(), self.b.create_block());
        let bits = if kind == Kind::F { kinds::DENSE_F64 } else { kinds::DENSE_I32 };
        let (xp, _) = self.array_guard(x, ix, 0xffff, Self::kind_word(kinds::ARRAY, bits), then, missb);
        self.b.switch_to_block(then);
        let at = self.elem_addr(xp, ix);
        self.b.ins().store(mem(), v, at, 0);
        let (fall, target) = self.succs();
        self.goto(fall);
        self.b.switch_to_block(missb);
        self.goto(target);
    }

    /// The typed array R[r] holds at the entry, if it holds one (`TypedFact`): its element type,
    /// data and length loaded once, here.
    fn typed_fact(&mut self, r: usize) -> TypedFact {
        let x = self.load_slot(r);
        let (objb, tb, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let ok = self.b.append_block_param(join, I8);
        let elem = self.b.append_block_param(join, I32);
        let data = self.b.append_block_param(join, I64);
        let len = self.b.append_block_param(join, I32);
        let (no, z32, z64) = (self.b.ins().iconst(I8, 0), self.k32(0), self.k64(0));
        let none = [no.into(), z32.into(), z64.into(), z32.into()];
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], join, &none);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload8(I32, mem(), xp, layout::KIND);
        let typed = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::TYPED as i64);
        self.b.ins().brif(typed, tb, &[], join, &none);
        self.b.switch_to_block(tb);
        let yes = self.b.ins().iconst(I8, 1);
        let e = self.b.ins().uload8(I32, mem(), xp, layout::HDR_A);
        let d = self.b.ins().load(I64, mem(), xp, layout::TYPED_DATA);
        let l = self.b.ins().load(I32, mem(), xp, layout::TYPED_LEN);
        self.b.ins().jump(join, &[yes.into(), e.into(), d.into(), l.into()]);
        self.b.switch_to_block(join);
        TypedFact { ok, elem, data, len }
    }

    /// When R[r] is a typed array known at the entry (`facts`): to `typed` if it is one (a guard),
    /// else on in a new block.
    fn typed_known(&mut self, r: usize, typed: Block) {
        let Some(f) = self.facts[r] else { return };
        let ok = self.guard(f.ok);
        let other = self.b.create_block();
        self.b.ins().brif(ok, typed, &[], other, &[]);
        self.b.switch_to_block(other);
    }

    /// A typed array's guard: `x` (R[r]) a typed array and `ix` below its length; then, in `then`,
    /// its element type and its data. A typed array known at the entry (`facts`) tests the index
    /// alone.
    fn typed_guard(&mut self, r: usize, x: ir::Value, ix: ir::Value, then: Block, miss: Block) -> (ir::Value, ir::Value) {
        let elem = self.b.append_block_param(then, I32);
        let data = self.b.append_block_param(then, I64);
        // R[r] holds what it held at the entry: no typed array there, none here.
        if let Some(f) = self.facts[r] {
            let (fast, fin) = (self.b.create_block(), self.b.create_block());
            let ok = self.guard(f.ok);
            self.b.ins().brif(ok, fast, &[], miss, &[]);
            self.b.switch_to_block(fast);
            let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, f.len);
            self.b.ins().brif(inside, fin, &[], miss, &[]);
            self.b.switch_to_block(fin);
            self.b.ins().jump(then, &[f.elem.into(), f.data.into()]);
            self.b.switch_to_block(then);
            return (elem, data);
        }
        let (objb, kindb, inb) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], miss, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload8(I32, mem(), xp, layout::KIND);
        let ok = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::TYPED as i64);
        let ok = self.guard(ok);
        self.b.ins().brif(ok, kindb, &[], miss, &[]);
        self.b.switch_to_block(kindb);
        let len = self.b.ins().load(I32, mem(), xp, layout::TYPED_LEN);
        let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, len);
        self.b.ins().brif(inside, inb, &[], miss, &[]);
        self.b.switch_to_block(inb);
        let e = self.b.ins().uload8(I32, mem(), xp, layout::HDR_A);
        let d = self.b.ins().load(I64, mem(), xp, layout::TYPED_DATA);
        self.b.ins().jump(then, &[e.into(), d.into()]);
        self.b.switch_to_block(then);
        (elem, data)
    }

    /// The address of element `ix` of `size` bytes at `data`.
    fn typed_addr(&mut self, data: ir::Value, ix: ir::Value, size: i64) -> ir::Value {
        let ix = self.b.ins().uextend(I64, ix);
        let off = if size == 1 { ix } else { self.b.ins().imul_imm_s(ix, size) };
        self.b.ins().iadd(data, off)
    }

    /// Branches on the element type `elem` to one block per type in `cases`, else to `other`.
    fn switch_elem(&mut self, elem: ir::Value, cases: &[(&[Elem], Block)], other: Block) {
        for (n, (types, block)) in cases.iter().enumerate() {
            let mut c = None;
            for t in types.iter() {
                let e = self.b.ins().icmp_imm_u(IntCC::Equal, elem, *t as i64);
                c = Some(match c {
                    None => e,
                    Some(c) => self.b.ins().bor(c, e),
                });
            }
            let next = if n + 1 == cases.len() { other } else { self.b.create_block() };
            self.b.ins().brif(c.unwrap(), *block, &[], next, &[]);
            if n + 1 < cases.len() {
                self.b.switch_to_block(next);
            }
        }
    }

    /// `GetTypedF` / `W`: the common element types inline (bytes, int32s, floats), the others
    /// through the handler; a miss is the jump.
    fn get_typed(&mut self, i: &Ins, kind: Kind, edges: &Edges) {
        let x = self.bits(i.b());
        let ix = self.index(i.c());
        let (then, missb, slow) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let (elem, data) = self.typed_guard(i.b(), x, ix, then, missb);
        let before = self.reps.clone();
        let (u8b, i32b) = (self.b.create_block(), self.b.create_block());
        if kind == Kind::F {
            let (f64b, f32b) = (self.b.create_block(), self.b.create_block());
            self.switch_elem(
                elem,
                &[(&[Elem::Uint8, Elem::Uint8Clamped], u8b), (&[Elem::Float64], f64b), (&[Elem::Float32], f32b), (&[Elem::Int32], i32b)],
                slow,
            );
            self.b.switch_to_block(f64b);
            let at = self.typed_addr(data, ix, 8);
            let v = self.b.ins().load(F64, raw(), at, 0);
            let v = self.canonical(v);
            self.hit(i, kind, v, edges);
            self.reps = before.clone();
            self.b.switch_to_block(f32b);
            let at = self.typed_addr(data, ix, 4);
            let v = self.b.ins().load(F32, raw(), at, 0);
            let v = self.b.ins().fpromote(F64, v);
            let v = self.canonical(v);
            self.hit(i, kind, v, edges);
            self.reps = before.clone();
        } else {
            self.switch_elem(elem, &[(&[Elem::Uint8, Elem::Uint8Clamped], u8b), (&[Elem::Int32], i32b)], slow);
        }
        self.b.switch_to_block(u8b);
        let at = self.typed_addr(data, ix, 1);
        let n = self.b.ins().uload8(I32, raw(), at, 0);
        let v = if kind == Kind::F { self.b.ins().fcvt_from_sint(F64, n) } else { n };
        self.hit(i, kind, v, edges);
        self.reps = before.clone();
        self.b.switch_to_block(i32b);
        let at = self.typed_addr(data, ix, 4);
        let n = self.b.ins().load(I32, raw(), at, 0);
        let v = if kind == Kind::F { self.b.ins().fcvt_from_sint(F64, n) } else { n };
        self.hit(i, kind, v, edges);
        self.reps = before.clone();

        self.b.switch_to_block(slow);
        self.guarded_step(i, Some(kind), edges);
        self.b.switch_to_block(missb);
        self.miss(i, edges);
    }

    /// `SetTypedF` / `W`: the common element types inline, the others through the handler; a
    /// miss is the jump.
    fn set_typed(&mut self, i: &Ins, kind: Kind) {
        let x = self.bits(i.a());
        let ix = self.index(i.b());
        let (then, missb, slow, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let val = if kind == Kind::F { self.f(i.c()) } else { self.w(i.c()) };
        let (elem, data) = self.typed_guard(i.a(), x, ix, then, missb);
        let (clampb, i32b) = (self.b.create_block(), self.b.create_block());
        if kind == Kind::F {
            let (f64b, f32b, u8b) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
            self.switch_elem(
                elem,
                &[(&[Elem::Uint8Clamped], clampb), (&[Elem::Float64], f64b), (&[Elem::Float32], f32b), (&[Elem::Uint8, Elem::Int8], u8b), (&[Elem::Int32, Elem::Uint32], i32b)],
                slow,
            );
            self.b.switch_to_block(f64b);
            let at = self.typed_addr(data, ix, 8);
            self.b.ins().store(raw(), val, at, 0);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(f32b);
            let at = self.typed_addr(data, ix, 4);
            let v = self.b.ins().fdemote(F32, val);
            self.b.ins().store(raw(), v, at, 0);
            self.b.ins().jump(done, &[]);
            // Clamped to [0, 255], rounded to even, NaN 0 (`typedarray::store`).
            self.b.switch_to_block(clampb);
            let zero = self.b.ins().f64const(0.0);
            let max = self.b.ins().f64const(255.0);
            let c = self.b.ins().fmax(val, zero);
            let c = self.b.ins().fmin(c, max);
            let c = self.b.ins().nearest(c);
            let n = self.b.ins().fcvt_to_uint_sat(I32, c);
            let at = self.typed_addr(data, ix, 1);
            self.b.ins().istore8(raw(), n, at, 0);
            self.b.ins().jump(done, &[]);
            // ToInt32, whose low bits are an `Int8` / `Uint8` element's, all of an `Int32` / `Uint32`
            // one's (ToUint32 has the same bits).
            self.b.switch_to_block(u8b);
            let n = self.to_int32(val);
            let at = self.typed_addr(data, ix, 1);
            self.b.ins().istore8(raw(), n, at, 0);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(i32b);
            let n = self.to_int32(val);
            let at = self.typed_addr(data, ix, 4);
            self.b.ins().store(raw(), n, at, 0);
            self.b.ins().jump(done, &[]);
        } else {
            let u8b = self.b.create_block();
            self.switch_elem(elem, &[(&[Elem::Uint8, Elem::Int8], u8b), (&[Elem::Uint8Clamped], clampb), (&[Elem::Int32, Elem::Uint32], i32b)], slow);
            self.b.switch_to_block(u8b);
            let at = self.typed_addr(data, ix, 1);
            self.b.ins().istore8(raw(), val, at, 0);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(clampb);
            let lo = self.k32(0);
            let hi = self.k32(255);
            let n = self.b.ins().smax(val, lo);
            let n = self.b.ins().smin(n, hi);
            let at = self.typed_addr(data, ix, 1);
            self.b.ins().istore8(raw(), n, at, 0);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(i32b);
            let at = self.typed_addr(data, ix, 4);
            self.b.ins().store(raw(), val, at, 0);
            self.b.ins().jump(done, &[]);
        }
        let (fall, target) = self.succs();
        self.b.switch_to_block(done);
        self.goto(fall);
        self.b.switch_to_block(slow);
        let edges = (State { rep: self.reps.clone(), init: self.init.clone(), some: self.some.clone() }, None);
        self.guarded_step(i, None, &edges);
        self.b.switch_to_block(missb);
        self.goto(target);
    }

    /// `GetLenW`: an array's length up to `i32::MAX`, a typed array's; anything else the jump.
    fn len_w(&mut self, i: &Ins, edges: &Edges) {
        let x = self.bits(i.b());
        let (objb, arr, other, typed, missb) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], missb, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload8(I32, mem(), xp, layout::KIND);
        let is_arr = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::ARRAY as i64);
        self.b.ins().brif(is_arr, arr, &[], other, &[]);
        self.b.switch_to_block(other);
        let is_typed = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::TYPED as i64);
        self.b.ins().brif(is_typed, typed, &[], missb, &[]);
        let before = self.reps.clone();
        self.b.switch_to_block(arr);
        let len = self.b.ins().load(I32, mem(), xp, layout::ARRAY_LEN);
        let fits = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, len, 0);
        let fitb = self.b.create_block();
        self.b.ins().brif(fits, fitb, &[], missb, &[]);
        self.b.switch_to_block(fitb);
        self.hit(i, Kind::W, len, edges);
        self.reps = before.clone();
        self.b.switch_to_block(typed);
        let len = self.b.ins().load(I32, mem(), xp, layout::TYPED_LEN);
        self.hit(i, Kind::W, len, edges);
        self.reps = before;
        self.b.switch_to_block(missb);
        self.miss(i, edges);
    }

    /// The element `ix` of a typed array (its element type `elem`, its `data`, `ix` below its length) for the
    /// common element types, each case handed to `on` (which ends its block): bytes and int32s as
    /// an `i32`, floats as an `f64` (exact, as `typedarray::load` reads them). Any other type
    /// goes to `other`.
    fn typed_cases(&mut self, elem: ir::Value, data: ir::Value, ix: ir::Value, other: Block, on: &mut dyn FnMut(&mut Self, Elt)) {
        let (u8b, i32b, f64b, f32b) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.switch_elem(
            elem,
            &[(&[Elem::Uint8, Elem::Uint8Clamped], u8b), (&[Elem::Int32], i32b), (&[Elem::Float64], f64b), (&[Elem::Float32], f32b)],
            other,
        );
        self.b.switch_to_block(u8b);
        let at = self.typed_addr(data, ix, 1);
        let n = self.b.ins().uload8(I32, raw(), at, 0);
        on(self, Elt::I(n));
        self.b.switch_to_block(i32b);
        let at = self.typed_addr(data, ix, 4);
        let n = self.b.ins().load(I32, raw(), at, 0);
        on(self, Elt::I(n));
        self.b.switch_to_block(f64b);
        let at = self.typed_addr(data, ix, 8);
        let f = self.b.ins().load(F64, raw(), at, 0);
        on(self, Elt::F(f));
        self.b.switch_to_block(f32b);
        let at = self.typed_addr(data, ix, 4);
        let f = self.b.ins().load(F32, raw(), at, 0);
        let f = self.b.ins().fpromote(F64, f);
        on(self, Elt::F(f));
    }

    /// `GetNumF` / `W`: a number of an array without holes or of a typed array at an int32 index
    /// inline (`number_at`); anything else (a hole, a getter, a string) through the handler.
    fn get_num(&mut self, i: &Ins, int: bool, imm: bool) {
        let x = self.bits(i.b());
        let ix = if imm { self.k32(opcode::sc(i.w) as i64) } else { self.int_index(i.c()) };
        let (then, typed, tthen, slow, join) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let res = self.b.append_block_param(join, if int { I32 } else { F64 });
        // The array the last read of this register proved (`num_cache`): its length and elements,
        // or a length of 0 when it is none.
        let len_out = self.b.append_block_param(join, I32);
        let elems_out = self.b.append_block_param(join, I64);
        let none = (self.k32(0), self.k64(0));
        // An element `v` read at `elems`: a number converted, anything else the slow path.
        let number = |g: &mut Self, v: ir::Value, len: ir::Value, elems: ir::Value| {
            let (intb, other, dblb) = (g.b.create_block(), g.b.create_block(), g.b.create_block());
            let is_int = g.is_int(v);
            g.b.ins().brif(is_int, intb, &[], other, &[]);
            g.b.switch_to_block(other);
            let is_double = g.is_double(v);
            g.b.ins().brif(is_double, dblb, &[], slow, &[]);
            g.b.switch_to_block(intb);
            let n = g.b.ins().ireduce(I32, v);
            let r = if int { n } else { g.b.ins().fcvt_from_sint(F64, n) };
            g.b.ins().jump(join, &[r.into(), len.into(), elems.into()]);
            g.b.switch_to_block(dblb);
            let d = g.b.ins().bitcast(F64, MemFlagsData::new(), v);
            let r = if int { g.to_int32(d) } else { g.canonical(d) };
            g.b.ins().jump(join, &[r.into(), len.into(), elems.into()]);
        };
        // A typed array known at the entry: straight to its element.
        self.typed_known(i.b(), typed);
        let full = self.b.create_block();
        match self.num_cache.filter(|c| c.0 == i.b()) {
            Some((_, len, elems)) => {
                // No code ran since that read: the array is the same, and so are its length and
                // its elements' block.
                let cached = self.b.create_block();
                let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, len);
                self.b.ins().brif(inside, cached, &[], full, &[]);
                self.b.switch_to_block(cached);
                let ix64 = self.b.ins().uextend(I64, ix);
                let off = self.b.ins().ishl_imm_u(ix64, 3);
                let at = self.b.ins().iadd(elems, off);
                let v = self.b.ins().load(I64, mem(), at, 0);
                number(self, v, len, elems);
            }
            None => {
                self.b.ins().jump(full, &[]);
            }
        }
        self.b.switch_to_block(full);
        let (xp, len) = self.array_guard(x, ix, Self::kind_word(0xff, kinds::HOLEY), Self::kind_word(kinds::ARRAY, 0), then, typed);
        self.b.switch_to_block(then);
        let elems = self.b.ins().load(I64, mem(), xp, layout::ARRAY_ELEMS);
        let ix64 = self.b.ins().uextend(I64, ix);
        let off = self.b.ins().ishl_imm_u(ix64, 3);
        let at = self.b.ins().iadd(elems, off);
        let v = self.b.ins().load(I64, mem(), at, 0);
        number(self, v, len, elems);

        self.b.switch_to_block(typed);
        let (elem, data) = self.typed_guard(i.b(), x, ix, tthen, slow);
        self.typed_cases(elem, data, ix, slow, &mut |g: &mut Self, e| {
            let r = match (e, int) {
                (Elt::I(n), true) => n,
                (Elt::I(n), false) => g.b.ins().fcvt_from_sint(F64, n),
                (Elt::F(f), true) => g.to_int32(f),
                (Elt::F(f), false) => g.canonical(f),
            };
            g.b.ins().jump(join, &[r.into(), none.0.into(), none.1.into()]);
        });

        self.b.switch_to_block(slow);
        let before = self.reps.clone();
        self.step_vm(i);
        let r = self.reload(i.a(), if int { Kind::W } else { Kind::F });
        self.b.ins().jump(join, &[r.into(), none.0.into(), none.1.into()]);
        self.reps = before;

        self.b.switch_to_block(join);
        self.set(i.a(), if int { Rep::Int } else { Rep::Float }, res);
        // The read wrote R[A]: an array in it is no longer the one proved.
        self.num_cache = (i.a() != i.b()).then_some((i.b(), len_out, elems_out));
    }

    /// `GetNumsF A B C` (`elements.rs`): a dense `f64[]` array, a `Float32Array` or a
    /// `Float64Array` that has the n elements from s read inline, one test of its kind (and element
    /// type) and length for all, each element as `Value::number` gives it (the canonical NaN);
    /// anything else through the handler (a step), whose registers are reloaded. The fuel mode
    /// sends every third to the handler.
    fn get_nums(&mut self, i: &Ins) {
        let (a, b) = (i.a(), i.b());
        let (start, n) = (i.c() & 15, (i.c() >> 4) + 1);
        let x = self.bits(b);
        let (objb, lenb, then, slow, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let typedb = self.b.create_block();
        self.b.set_cold_block(slow);
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let word = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
        let dense = self.b.ins().icmp_imm_u(IntCC::Equal, word, Self::kind_word(kinds::ARRAY, kinds::DENSE_F64) as i64);
        self.b.ins().brif(dense, lenb, &[], typedb, &[]);
        self.b.switch_to_block(lenb);
        let len = self.b.ins().uload32(mem(), xp, layout::ARRAY_LEN);
        let all = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, len, (start + n) as i64);
        self.b.ins().brif(all, then, &[], slow, &[]);
        self.b.switch_to_block(then);
        let before = self.reps.clone();
        let elems = self.b.ins().load(I64, mem(), xp, layout::ARRAY_ELEMS);
        for k in 0..n {
            let d = self.b.ins().load(F64, mem(), elems, (8 * (start + k)) as i32);
            let d = self.canonical(d);
            self.set(a + k, Rep::Float, d);
        }
        self.b.ins().jump(join, &[]);
        let after = self.reps.clone();
        // A typed array of floats: its elements as doubles, each as `Value::number` gives it.
        self.b.switch_to_block(typedb);
        for (elem, size) in [(Elem::Float32, 4), (Elem::Float64, 8)] {
            let (hit, inb, other) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
            let is = self.b.ins().icmp_imm_u(IntCC::Equal, word, Self::kind_word(kinds::TYPED, elem as u8) as i64);
            self.b.ins().brif(is, hit, &[], other, &[]);
            self.b.switch_to_block(hit);
            let len = self.b.ins().uload32(mem(), xp, layout::TYPED_LEN);
            let all = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, len, (start + n) as i64);
            self.b.ins().brif(all, inb, &[], slow, &[]);
            self.b.switch_to_block(inb);
            self.reps = before.clone();
            let data = self.b.ins().load(I64, mem(), xp, layout::TYPED_DATA);
            for k in 0..n {
                let at = (size * (start + k)) as i32;
                let d = if size == 4 {
                    let f = self.b.ins().load(F32, mem(), data, at);
                    self.b.ins().fpromote(F64, f)
                } else {
                    self.b.ins().load(F64, mem(), data, at)
                };
                let d = self.canonical(d);
                self.set(a + k, Rep::Float, d);
            }
            self.b.ins().jump(join, &[]);
            assert!(self.reps == after, "tsundere-jit: {}: GetNumsF's paths disagree at pc {}", self.p.name, i.pc);
            self.b.switch_to_block(other);
        }
        self.b.ins().jump(slow, &[]);
        self.b.switch_to_block(slow);
        self.reps = before;
        self.step_vm(i);
        for k in 0..n {
            let d = self.reload(a + k, Kind::F);
            self.set(a + k, Rep::Float, d);
        }
        self.b.ins().jump(join, &[]);
        assert!(self.reps == after, "tsundere-jit: {}: GetNumsF's paths disagree at pc {}", self.p.name, i.pc);
        self.b.switch_to_block(join);
    }

    /// `GetElems A B C` (`elems.rs`): the n elements from s of an array without holes, a
    /// `Float32Array` or a `Float64Array` that has them all read inline, one test of its kind (and
    /// element type) and length for all, each as `GetElemI` gives it (an array's element with its
    /// count, a float as `Value::number` makes it), written to the frame at once; anything else
    /// through the handler (a step). The fuel mode sends every third to the handler.
    fn get_elems(&mut self, i: &Ins) {
        let (a, b) = (i.a(), i.b());
        let (start, n) = (i.c() & 15, (i.c() >> 4) + 1);
        let x = self.bits(b);
        let (objb, arrb, arrin, typedb, slow, join) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let word = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
        let masked = self.b.ins().band_imm_u(word, Self::kind_word(0xff, kinds::HOLEY) as i64);
        let holeless = self.b.ins().icmp_imm_u(IntCC::Equal, masked, Self::kind_word(kinds::ARRAY, 0) as i64);
        self.b.ins().brif(holeless, arrb, &[], typedb, &[]);
        self.b.switch_to_block(arrb);
        let len = self.b.ins().uload32(mem(), xp, layout::ARRAY_LEN);
        let all = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, len, (start + n) as i64);
        self.b.ins().brif(all, arrin, &[], slow, &[]);
        self.b.switch_to_block(arrin);
        let before = self.reps.clone();
        let elems = self.b.ins().load(I64, mem(), xp, layout::ARRAY_ELEMS);
        let vals: Vec<ir::Value> = (0..n).map(|k| self.b.ins().load(I64, mem(), elems, (8 * (start + k)) as i32)).collect();
        // Each counted before any register's old value is released (the array holds them all).
        for &v in &vals {
            self.incref_if_heap(v);
        }
        for (k, &v) in vals.iter().enumerate() {
            self.set_frame(a + k, v);
            self.set(a + k, Rep::Loaded, v);
        }
        self.b.ins().jump(join, &[]);
        let after = self.reps.clone();
        self.b.switch_to_block(typedb);
        for (elem, size) in [(Elem::Float32, 4), (Elem::Float64, 8)] {
            let (hit, inb, other) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
            let is = self.b.ins().icmp_imm_u(IntCC::Equal, word, Self::kind_word(kinds::TYPED, elem as u8) as i64);
            self.b.ins().brif(is, hit, &[], other, &[]);
            self.b.switch_to_block(hit);
            let len = self.b.ins().uload32(mem(), xp, layout::TYPED_LEN);
            let all = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, len, (start + n) as i64);
            self.b.ins().brif(all, inb, &[], slow, &[]);
            self.b.switch_to_block(inb);
            self.reps = before.clone();
            let data = self.b.ins().load(I64, mem(), xp, layout::TYPED_DATA);
            for k in 0..n {
                let at = (size * (start + k)) as i32;
                let d = if size == 4 {
                    let f = self.b.ins().load(F32, mem(), data, at);
                    self.b.ins().fpromote(F64, f)
                } else {
                    self.b.ins().load(F64, mem(), data, at)
                };
                let d = self.canonical(d);
                let v = self.b.ins().bitcast(I64, MemFlagsData::new(), d);
                self.set_frame(a + k, v);
                self.set(a + k, Rep::Loaded, v);
            }
            self.b.ins().jump(join, &[]);
            assert!(self.reps == after, "tsundere-jit: {}: GetElems' paths disagree at pc {}", self.p.name, i.pc);
            self.b.switch_to_block(other);
        }
        self.b.ins().jump(slow, &[]);
        self.b.switch_to_block(slow);
        self.reps = before;
        self.step_vm(i);
        for k in 0..n {
            let v = self.load_slot(a + k);
            self.set(a + k, Rep::Loaded, v);
        }
        self.b.ins().jump(join, &[]);
        assert!(self.reps == after, "tsundere-jit: {}: GetElems' paths disagree at pc {}", self.p.name, i.pc);
        self.b.switch_to_block(join);
    }

    /// `GetElem` / `GetElemI`: an element of an array without holes or of a typed array at an
    /// int32 index inline; anything else through the handler.
    fn get_elem(&mut self, i: &Ins, imm: bool) {
        let x = self.bits(i.b());
        let ix = if imm { self.k32(opcode::sc(i.w) as i64) } else { self.int_index(i.c()) };
        let (then, typed, tthen, slow, join) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let res = self.b.append_block_param(join, I64);
        // A typed array's element is a number: its fast path stores it without a count.
        let numb = self.b.create_block();
        let num = self.b.append_block_param(numb, I64);
        self.typed_known(i.b(), typed);
        let (xp, _) = self.array_guard(x, ix, Self::kind_word(0xff, kinds::HOLEY), Self::kind_word(kinds::ARRAY, 0), then, typed);
        self.b.switch_to_block(then);
        let at = self.elem_addr(xp, ix);
        let v = self.b.ins().load(I64, mem(), at, 0);
        self.incref_if_heap(v);
        let before = self.reps.clone();
        self.write_through(i.a(), v, true);
        self.b.ins().jump(join, &[v.into()]);
        self.reps = before.clone();

        self.b.switch_to_block(typed);
        let (elem, data) = self.typed_guard(i.b(), x, ix, tthen, slow);
        self.typed_cases(elem, data, ix, slow, &mut |g: &mut Self, e| {
            let v = match e {
                Elt::I(n) => g.box_int(n),
                Elt::F(f) => {
                    let f = g.canonical(f);
                    g.b.ins().bitcast(I64, MemFlagsData::new(), f)
                }
            };
            g.b.ins().jump(numb, &[v.into()]);
        });
        self.b.switch_to_block(numb);
        self.write_through(i.a(), num, true);
        self.b.ins().jump(join, &[num.into()]);
        self.reps = before.clone();

        self.b.switch_to_block(slow);
        self.step_vm(i);
        let r = self.load_slot(i.a());
        self.b.ins().jump(join, &[r.into()]);
        self.reps = before;

        self.b.switch_to_block(join);
        self.set(i.a(), Rep::Loaded, res);
    }

    /// `SetElem`: an element of an ordinary array without holes, open, below its length, and a
    /// number into a typed array of a common element type, inline; anything else through the
    /// handler.
    fn set_elem(&mut self, i: &Ins) {
        let x = self.bits(i.a());
        let ix = self.int_index(i.b());
        let v = self.bits(i.c());
        let (then, typed, tthen, slow, done) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let denseb = self.b.create_block();
        self.typed_known(i.a(), typed);
        let (xp, _) = self.array_guard(x, ix, 0xffff, Self::kind_word(kinds::ARRAY, 0), then, denseb);
        self.b.switch_to_block(then);
        let at = self.elem_addr(xp, ix);
        self.incref_if_heap(v);
        self.set_at(at, 0, v);
        self.b.ins().jump(done, &[]);

        // A number into a dense array, as its kind holds it (`elems.rs`, `dense_number`): a double
        // or an int32 into an `f64[]` (the int32 as a double), an int32 into an `i32[]`.
        self.b.switch_to_block(denseb);
        let (objb, f64b, inside, store) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let stored = self.b.append_block_param(inside, I64);
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], typed, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
        let is_f64 = self.b.ins().icmp_imm_u(IntCC::Equal, kind, Self::kind_word(kinds::ARRAY, kinds::DENSE_F64) as i64);
        let v_int = self.is_int(v);
        let other = self.b.create_block();
        self.b.ins().brif(is_f64, f64b, &[], other, &[]);
        self.b.switch_to_block(other);
        let is_i32 = self.b.ins().icmp_imm_u(IntCC::Equal, kind, Self::kind_word(kinds::ARRAY, kinds::DENSE_I32) as i64);
        let int_ok = self.b.ins().band(is_i32, v_int);
        self.b.ins().brif(int_ok, inside, &[v.into()], typed, &[]);
        self.b.switch_to_block(f64b);
        let (intv, notint) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(v_int, intv, &[], notint, &[]);
        self.b.switch_to_block(intv);
        let n = self.b.ins().ireduce(I32, v);
        let f = self.b.ins().fcvt_from_sint(F64, n);
        let f = self.b.ins().bitcast(I64, MemFlagsData::new(), f);
        self.b.ins().jump(inside, &[f.into()]);
        self.b.switch_to_block(notint);
        let v_dbl = self.is_double(v);
        self.b.ins().brif(v_dbl, inside, &[v.into()], typed, &[]);
        self.b.switch_to_block(inside);
        let len = self.b.ins().load(I32, mem(), xp, layout::ARRAY_LEN);
        let below = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, len);
        self.b.ins().brif(below, store, &[], typed, &[]);
        self.b.switch_to_block(store);
        // Nothing is released: the element is a number.
        let at = self.elem_addr(xp, ix);
        self.b.ins().store(mem(), stored, at, 0);
        self.b.ins().jump(done, &[]);

        // A number into a typed array, converted as its element type converts it.
        self.b.switch_to_block(typed);
        let (elem, data) = self.typed_guard(i.a(), x, ix, tthen, slow);
        let (intv, other, dblv) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let is_int = self.is_int(v);
        self.b.ins().brif(is_int, intv, &[], other, &[]);
        self.b.switch_to_block(other);
        let is_double = self.is_double(v);
        self.b.ins().brif(is_double, dblv, &[], slow, &[]);
        for int in [true, false] {
            self.b.switch_to_block(if int { intv } else { dblv });
            let n = self.b.ins().ireduce(I32, v);
            let d = self.b.ins().bitcast(F64, MemFlagsData::new(), v);
            let (u8b, clampb, i32b, f64b, f32b) =
                (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
            let cases: Vec<(&[Elem], Block)> = vec![
                (&[Elem::Uint8Clamped], clampb),
                (&[Elem::Float64], f64b),
                (&[Elem::Float32], f32b),
                (&[Elem::Uint8, Elem::Int8], u8b),
                (&[Elem::Int32, Elem::Uint32], i32b),
            ];
            self.switch_elem(elem, &cases, slow);
            let f = if int {
                self.b.switch_to_block(u8b);
                let at = self.typed_addr(data, ix, 1);
                self.b.ins().istore8(raw(), n, at, 0);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(i32b);
                let at = self.typed_addr(data, ix, 4);
                self.b.ins().store(raw(), n, at, 0);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(clampb);
                let lo = self.k32(0);
                let hi = self.k32(255);
                let c = self.b.ins().smax(n, lo);
                let c = self.b.ins().smin(c, hi);
                let at = self.typed_addr(data, ix, 1);
                self.b.ins().istore8(raw(), c, at, 0);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(f64b);
                self.b.ins().fcvt_from_sint(F64, n)
            } else {
                // ToInt32 (`to_int32`): its low bits are what a byte or an int32 element keeps.
                self.b.switch_to_block(u8b);
                let n = self.to_int32(d);
                let at = self.typed_addr(data, ix, 1);
                self.b.ins().istore8(raw(), n, at, 0);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(i32b);
                let n = self.to_int32(d);
                let at = self.typed_addr(data, ix, 4);
                self.b.ins().store(raw(), n, at, 0);
                self.b.ins().jump(done, &[]);
                let f = d;
                self.b.switch_to_block(clampb);
                let zero = self.b.ins().f64const(0.0);
                let max = self.b.ins().f64const(255.0);
                let c = self.b.ins().fmax(f, zero);
                let c = self.b.ins().fmin(c, max);
                let c = self.b.ins().nearest(c);
                let n = self.b.ins().fcvt_to_uint_sat(I32, c);
                let at = self.typed_addr(data, ix, 1);
                self.b.ins().istore8(raw(), n, at, 0);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(f64b);
                f
            };
            let at = self.typed_addr(data, ix, 8);
            self.b.ins().store(raw(), f, at, 0);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(f32b);
            let f = if int { self.b.ins().fcvt_from_sint(F64, n) } else { d };
            let g = self.b.ins().fdemote(F32, f);
            let at = self.typed_addr(data, ix, 4);
            self.b.ins().store(raw(), g, at, 0);
            self.b.ins().jump(done, &[]);
        }

        self.b.switch_to_block(slow);
        let before = self.reps.clone();
        self.step_vm(i);
        self.b.ins().jump(done, &[]);
        self.reps = before;
        self.b.switch_to_block(done);
    }

    /// `SetNumF` / `SetNumW`: the typed value R[C] into an element below the length of a typed
    /// array (converted as its element type converts), of a dense array (as its kind holds it) or
    /// of an open array without holes (the number boxed, the element it replaces released),
    /// inline; anything else (another receiver, an index past the length, an element type with no
    /// inline store) through the handler, whose slow path is the generic write.
    fn set_num(&mut self, i: &Ins, int: bool) {
        let x = self.bits(i.a());
        let ix = self.index(i.b());
        let val = if int { self.w(i.c()) } else { self.f(i.c()) };
        let (objb, typedb, tin, arrb, slow, done) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let elem = self.b.append_block_param(tin, I32);
        let data = self.b.append_block_param(tin, I64);
        // A typed array known at the entry: the index alone.
        if let Some(f) = self.facts[i.a()] {
            let (fast, fin, general) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
            let ok = self.guard(f.ok);
            self.b.ins().brif(ok, fast, &[], general, &[]);
            self.b.switch_to_block(fast);
            let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, f.len);
            self.b.ins().brif(inside, fin, &[], slow, &[]);
            self.b.switch_to_block(fin);
            self.b.ins().jump(tin, &[f.elem.into(), f.data.into()]);
            self.b.switch_to_block(general);
        }
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let word = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
        let kind = self.b.ins().band_imm_u(word, 0xff);
        let is_typed = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::TYPED as i64);
        self.b.ins().brif(is_typed, typedb, &[], arrb, &[]);

        // A typed array's element.
        self.b.switch_to_block(typedb);
        let len = self.b.ins().load(I32, mem(), xp, layout::TYPED_LEN);
        let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, len);
        let tload = self.b.create_block();
        self.b.ins().brif(inside, tload, &[], slow, &[]);
        self.b.switch_to_block(tload);
        let e = self.b.ins().uload8(I32, mem(), xp, layout::HDR_A);
        let d = self.b.ins().load(I64, mem(), xp, layout::TYPED_DATA);
        self.b.ins().jump(tin, &[e.into(), d.into()]);
        self.b.switch_to_block(tin);
        let (u8b, clampb, i32b, f64b, f32b) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.switch_elem(
            elem,
            &[(&[Elem::Uint8, Elem::Int8], u8b), (&[Elem::Uint8Clamped], clampb), (&[Elem::Int32, Elem::Uint32], i32b), (&[Elem::Float64], f64b), (&[Elem::Float32], f32b)],
            slow,
        );
        // An int32 as it is, a double through ToInt32: the low bits are a byte's, all of them an
        // int32 element's.
        let n = |g: &mut Self| if int { val } else { g.to_int32(val) };
        let d = |g: &mut Self| if int { g.b.ins().fcvt_from_sint(F64, val) } else { val };
        self.b.switch_to_block(u8b);
        let v = n(self);
        let at = self.typed_addr(data, ix, 1);
        self.b.ins().istore8(raw(), v, at, 0);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(i32b);
        let v = n(self);
        let at = self.typed_addr(data, ix, 4);
        self.b.ins().store(raw(), v, at, 0);
        self.b.ins().jump(done, &[]);
        // Clamped to [0, 255]: an int32 at once, a double rounded to even, NaN 0 (`typedarray::store`).
        self.b.switch_to_block(clampb);
        let c = if int {
            let lo = self.k32(0);
            let hi = self.k32(255);
            let c = self.b.ins().smax(val, lo);
            self.b.ins().smin(c, hi)
        } else {
            let zero = self.b.ins().f64const(0.0);
            let max = self.b.ins().f64const(255.0);
            let c = self.b.ins().fmax(val, zero);
            let c = self.b.ins().fmin(c, max);
            let c = self.b.ins().nearest(c);
            self.b.ins().fcvt_to_uint_sat(I32, c)
        };
        let at = self.typed_addr(data, ix, 1);
        self.b.ins().istore8(raw(), c, at, 0);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(f64b);
        let v = d(self);
        let at = self.typed_addr(data, ix, 8);
        self.b.ins().store(raw(), v, at, 0);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(f32b);
        let v = d(self);
        let v = self.b.ins().fdemote(F32, v);
        let at = self.typed_addr(data, ix, 4);
        self.b.ins().store(raw(), v, at, 0);
        self.b.ins().jump(done, &[]);

        // An array's element: a dense one's of its kind, an ordinary one's (open, no holes).
        self.b.switch_to_block(arrb);
        let (arrin, f64a, i32a, plain, n1, n2, store) = (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
        );
        let bits = self.b.append_block_param(store, I64);
        let is_arr = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::ARRAY as i64);
        self.b.ins().brif(is_arr, arrin, &[], slow, &[]);
        self.b.switch_to_block(arrin);
        let len = self.b.ins().load(I32, mem(), xp, layout::ARRAY_LEN);
        let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, len);
        let wf = self.b.ins().icmp_imm_u(IntCC::Equal, word, Self::kind_word(kinds::ARRAY, kinds::DENSE_F64) as i64);
        let wf = self.b.ins().band(wf, inside);
        self.b.ins().brif(wf, f64a, &[], n1, &[]);
        self.b.switch_to_block(n1);
        let wi = self.b.ins().icmp_imm_u(IntCC::Equal, word, Self::kind_word(kinds::ARRAY, kinds::DENSE_I32) as i64);
        let wi = self.b.ins().band(wi, inside);
        self.b.ins().brif(wi, i32a, &[], n2, &[]);
        self.b.switch_to_block(n2);
        let wp = self.b.ins().icmp_imm_u(IntCC::Equal, word, Self::kind_word(kinds::ARRAY, 0) as i64);
        let wp = self.b.ins().band(wp, inside);
        self.b.ins().brif(wp, plain, &[], slow, &[]);
        self.b.switch_to_block(f64a);
        let v = d(self);
        let v = self.b.ins().bitcast(I64, MemFlagsData::new(), v);
        self.b.ins().jump(store, &[v.into()]);
        self.b.switch_to_block(i32a);
        let v = n(self);
        let v = self.box_int(v);
        self.b.ins().jump(store, &[v.into()]);
        // Nothing is released: a dense array's element is a number.
        self.b.switch_to_block(store);
        let at = self.elem_addr(xp, ix);
        self.b.ins().store(mem(), bits, at, 0);
        self.b.ins().jump(done, &[]);
        // The number as a value (boxed); the element it replaces may be a heap value.
        self.b.switch_to_block(plain);
        let v = if int { self.box_int(val) } else { self.b.ins().bitcast(I64, MemFlagsData::new(), val) };
        let at = self.elem_addr(xp, ix);
        self.set_at(at, 0, v);
        self.b.ins().jump(done, &[]);

        self.b.switch_to_block(slow);
        let before = self.reps.clone();
        self.step_vm(i);
        self.b.ins().jump(done, &[]);
        self.reps = before;
        self.b.switch_to_block(done);
    }

    // ---------------------------------------------------------------------------------------------
    // Allocation

    /// Pops a cell of `size` bytes (a size class's: at most `MAX_SMALL`) off the heap's free list,
    /// as `rt::alloc` does: its address. An empty list goes to `slow` (the VM allocates), and so
    /// does every third pop in the fuel mode (`guard`). Nothing collects here, and nothing between
    /// the pop and the store of the new value can: no call runs.
    fn pop_cell(&mut self, size: usize, slow: Block) -> ir::Value {
        let head = self.k64(vmj::free_list(size) as u64);
        let cell = self.b.ins().load(I64, mem(), head, 0);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, cell, 0);
        let some = self.guard(some);
        let pop = self.b.create_block();
        self.b.ins().brif(some, pop, &[], slow, &[]);
        self.b.switch_to_block(pop);
        let next = self.b.ins().load(I64, mem(), cell, layout::FREE_NEXT);
        self.b.ins().store(mem(), next, head, 0);
        if let Some(c) = vmj::alloc_counter() {
            let at = self.k64(c as u64);
            let n = self.b.ins().load(I64, mem(), at, 0);
            let n = self.b.ins().iadd_imm_s(n, 1);
            self.b.ins().store(mem(), n, at, 0);
        }
        cell
    }

    /// The value of the object at `cell`.
    fn object_value(&mut self, cell: ir::Value) -> ir::Value {
        let tag = self.k64(layout::OBJECT_TAG);
        self.b.ins().bor(cell, tag)
    }

    /// The values `NewArr` / `NewObj` move in: R[B..B+n] as bits (a frame register's count moves).
    fn gather(&mut self, b: usize, n: usize) -> (Vec<ir::Value>, Vec<bool>) {
        let moved: Vec<bool> = (b..b + n).map(|r| self.reps[r].in_frame()).collect();
        let vals = (b..b + n).map(|r| self.bits(r)).collect();
        (vals, moved)
    }

    /// The VM's slow path of an allocation: `vals` stored on the stack and handed to `f` (`args`
    /// first, then their address and their number), which returns the new value.
    fn alloc_call(&mut self, f: usize, args: &[ir::Value], vals: &[ir::Value]) -> ir::Value {
        let slot = self.scratch();
        for (j, v) in vals.iter().enumerate() {
            self.b.ins().stack_store(I64, *v, slot, (8 * j) as i32);
        }
        let at = self.b.ins().stack_addr(I64, slot, 0);
        let len = self.k64(vals.len() as u64);
        let mut all = args.to_vec();
        all.extend([at, len]);
        let types = vec![I64; all.len()];
        self.call_fn(f, &types, Some(I64), &all).unwrap()
    }

    /// After a literal took the values of R[B..]: each is undefined (a frame register's count went
    /// into the new value), and R[A] holds the new value.
    fn literal_made(&mut self, a: usize, b: usize, moved: &[bool], v: ir::Value) {
        let undef = self.k64(Value::UNDEFINED.bits());
        for (j, &m) in moved.iter().enumerate() {
            let r = b + j;
            if m {
                self.b.ins().store(mem(), undef, self.base, (8 * r) as i32);
                self.reps[r] = Rep::Frame;
            } else {
                self.set(r, Rep::Boxed, undef);
            }
        }
        self.write_through(a, v, true);
    }

    /// The kind of dense array (`DENSE_F64`, `DENSE_I32`) an array literal is made as at once: the
    /// next instruction makes it one (`ToDense` of R[A]) and each of its values is a number of the
    /// kind compiled code holds, which it stores as the conversion would (an int32 widened). The
    /// `ToDense` then finds the array of its kind and does nothing.
    fn dense_literal(&self, i: &Ins) -> Option<u8> {
        let next = self.plan.ins.get(self.at + 1)?;
        if next.pc != i.next() || next.class != Class::ToDense || next.a() != i.a() {
            return None;
        }
        let int = next.b() == 1;
        let vals = i.b()..i.b() + i.c();
        if int {
            vals.clone().all(|r| self.reps[r] == Rep::Int).then_some(kinds::DENSE_I32)
        } else {
            vals.clone().all(|r| matches!(self.reps[r], Rep::Int | Rep::Float)).then_some(kinds::DENSE_F64)
        }
    }

    /// The kind of dense array (`DENSE_F64`, `DENSE_I32`) an array of the template `t` is made as at
    /// once: the next instruction makes it one (`ToDense` of R[A]) and every value is a number.
    fn dense_template(&self, i: &Ins, t: &[Value]) -> Option<u8> {
        let next = self.plan.ins.get(self.at + 1)?;
        if next.pc != i.next() || next.class != Class::ToDense || next.a() != i.a() || !t.iter().all(|v| v.to_f64().is_some()) {
            return None;
        }
        Some(if next.b() == 1 { kinds::DENSE_I32 } else { kinds::DENSE_F64 })
    }

    /// The bits of R[r] as an element of a dense array of the kind `dense`: a double, or an int32.
    fn dense_bits(&mut self, r: usize, dense: u8) -> ir::Value {
        if dense == kinds::DENSE_I32 {
            return self.bits(r);
        }
        let f = match self.reps[r] {
            Rep::Int => {
                let x = self.b.use_var(self.vi[r]);
                self.b.ins().fcvt_from_sint(F64, x)
            }
            _ => self.b.use_var(self.vf[r]),
        };
        self.b.ins().bitcast(I64, MemFlagsData::new(), f)
    }

    /// A new array at `cell` of `size` bytes, holding `elems` in its own room (`object.rs`,
    /// "Storage" at `Array`), `hdr_a` its bits (a dense kind): `alloc_array` and the stores of
    /// `new_array_moved`.
    fn init_array(&mut self, cell: ir::Value, size: usize, hdr_a: u8, elems: &[ir::Value]) -> ir::Value {
        let room = (size - layout::ARRAY_HEAD as usize) / 8;
        let hdr = self.k64(vmj::header_word(kinds::ARRAY, hdr_a, 0, room as u8));
        self.b.ins().store(mem(), hdr, cell, 0);
        let shape_at = self.k64(vmj::array_shape_at() as u64);
        let shape = self.b.ins().load(I64, mem(), shape_at, 0);
        self.b.ins().store(mem(), shape, cell, layout::SHAPE);
        let zero = self.k64(0);
        self.b.ins().store(mem(), zero, cell, layout::EXTRA);
        let len_cap = self.k64(elems.len() as u64 | (room as u64) << 32);
        self.b.ins().store(mem(), len_cap, cell, layout::ARRAY_LEN);
        let own = self.b.ins().iadd_imm_s(cell, layout::ARRAY_HEAD as i64);
        self.b.ins().store(mem(), own, cell, layout::ARRAY_ELEMS);
        // `holes`, and the padding after it.
        self.b.ins().store(mem(), zero, cell, layout::ARRAY_HOLES);
        for (j, v) in elems.iter().enumerate() {
            self.b.ins().store(mem(), *v, cell, layout::ARRAY_HEAD + 8 * j as i32);
        }
        self.object_value(cell)
    }

    /// `NewArr A B C`: the C values at R[B..] (compiled ones boxed, the frame's moved out of it)
    /// made an array inline, in a cell off the free list, or by the VM (`vmj::new_array`); R[B..]
    /// are undefined after it. An array literal that the next instruction makes dense is made
    /// dense at once when its values allow (`dense_literal`).
    fn new_arr(&mut self, i: &Ins) {
        let (a, b, n) = (i.a(), i.b(), i.c());
        let dense = if n <= layout::ARRAY_INLINE_MAX { self.dense_literal(i) } else { None };
        let elems: Option<Vec<ir::Value>> = dense.map(|kind| (b..b + n).map(|r| self.dense_bits(r, kind)).collect());
        let (vals, moved) = self.gather(b, n);
        let (slow, join) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let arr = self.b.append_block_param(join, I64);
        if n <= layout::ARRAY_INLINE_MAX {
            let size = vmj::cell_room(layout::ARRAY_HEAD as usize + 8 * n);
            let cell = self.pop_cell(size, slow);
            let v = self.init_array(cell, size, dense.unwrap_or(0), elems.as_deref().unwrap_or(&vals));
            self.b.ins().jump(join, &[v.into()]);
        } else {
            self.b.ins().jump(slow, &[]);
        }
        self.b.switch_to_block(slow);
        let made = self.alloc_call(vmj::new_array as *const () as usize, &[], &vals);
        self.b.ins().jump(join, &[made.into()]);
        self.b.switch_to_block(join);
        self.literal_made(a, b, &moved, arr);
    }

    /// `NewArrK A Bx`: an array of the function's template Bx (numbers and primitives: nothing to
    /// count), made inline as `NewArr` makes one, or by the VM from the template itself (which
    /// lives as long as the function's code).
    fn new_arr_k(&mut self, i: &Ins) {
        let t: &[Value] = &self.p.arrays[opcode::bx(i.w)];
        let (n, at) = (t.len(), t.as_ptr() as u64);
        let (slow, join) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let arr = self.b.append_block_param(join, I64);
        if n <= layout::ARRAY_INLINE_MAX {
            // A template of numbers that the next instruction makes dense is made dense at once, each
            // number as `dense::make` converts it (`Value::number`, an int32 through ToInt32).
            let dense = self.dense_template(i, t);
            let vals: Vec<ir::Value> = match dense {
                Some(kind) => t
                    .iter()
                    .map(|v| {
                        let f = v.to_f64().unwrap();
                        let b = if kind == kinds::DENSE_I32 { Value::int(tsundere_core::number::to_int32(f)) } else { Value::number(f) };
                        self.k64(b.bits())
                    })
                    .collect(),
                None => t.iter().map(|v| self.k64(v.bits())).collect(),
            };
            let size = vmj::cell_room(layout::ARRAY_HEAD as usize + 8 * n);
            let cell = self.pop_cell(size, slow);
            let v = self.init_array(cell, size, dense.unwrap_or(0), &vals);
            self.b.ins().jump(join, &[v.into()]);
        } else {
            self.b.ins().jump(slow, &[]);
        }
        self.b.switch_to_block(slow);
        let (at, len) = (self.k64(at), self.k64(n as u64));
        let made = self.call_fn(vmj::new_array as *const () as usize, &[I64, I64], Some(I64), &[at, len]).unwrap();
        self.b.ins().jump(join, &[made.into()]);
        self.b.switch_to_block(join);
        self.write_through(i.a(), arr, true);
    }

    /// `NewObj A B C` with its shape: an object literal of the C values at R[B..], made inline as
    /// `op_newobj` makes it (the slots past the values undefined), or by the VM
    /// (`vmj::new_object`).
    fn new_obj(&mut self, i: &Ins) {
        let (a, b, n) = (i.a(), i.b(), i.c());
        // The literal's shape, in the realm that runs it (the words after the instruction, set
        // when the module was loaded: `Proto::literals_in_realm`).
        let shape = self.p.code[i.pc + 1] as u64 | (self.p.code[i.pc + 2] as u64) << 32;
        let cap = unsafe { vmj::literal_cap(shape as usize) };
        let (vals, moved) = self.gather(b, n);
        let (slow, join) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let obj = self.b.append_block_param(join, I64);
        let size = layout::INLINE as usize + 8 * cap;
        if size <= layout::MAX_SMALL {
            let cell = self.pop_cell(vmj::cell_room(size), slow);
            let hdr = self.k64(vmj::header_word(kinds::OBJECT, 0, 0, 0));
            self.b.ins().store(mem(), hdr, cell, 0);
            let s = self.k64(shape);
            self.b.ins().store(mem(), s, cell, layout::SHAPE);
            let zero = self.k64(0);
            self.b.ins().store(mem(), zero, cell, layout::EXTRA);
            let undef = self.k64(Value::UNDEFINED.bits());
            for j in 0..cap {
                let v = if j < n { vals[j] } else { undef };
                self.b.ins().store(mem(), v, cell, layout::INLINE + 8 * j as i32);
            }
            let v = self.object_value(cell);
            self.b.ins().jump(join, &[v.into()]);
        } else {
            self.b.ins().jump(slow, &[]);
        }
        self.b.switch_to_block(slow);
        let s = self.k64(shape);
        let made = self.alloc_call(vmj::new_object as *const () as usize, &[s], &vals);
        self.b.ins().jump(join, &[made.into()]);
        self.b.switch_to_block(join);
        self.literal_made(a, b, &moved, obj);
    }

    /// `NewTarget A C`: R[A] takes the new target from the VM (undefined after: a call without
    /// `new` finds it so); a class constructor called without `new` (C) raises in the handler.
    fn new_target(&mut self, i: &Ins) {
        let nt = self.b.ins().load(I64, mem(), self.vm, layout::VM_NEW_TARGET);
        let (take, slow, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        if i.c() != 0 {
            let none = self.b.ins().icmp_imm_u(IntCC::Equal, nt, Value::UNDEFINED.bits() as i64);
            self.b.ins().brif(none, slow, &[], take, &[]);
        } else {
            self.b.ins().jump(take, &[]);
        }
        self.b.switch_to_block(take);
        // The VM's count moves to the register.
        let undef = self.k64(Value::UNDEFINED.bits());
        self.b.ins().store(mem(), undef, self.vm, layout::VM_NEW_TARGET);
        let before = self.reps.clone();
        self.set_frame(i.a(), nt);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(slow);
        self.step_vm(i);
        self.b.ins().jump(done, &[]);
        self.reps = before;
        self.b.switch_to_block(done);
        self.reps[i.a()] = Rep::Frame;
    }

    /// `JLooseEq` / `JLooseNe`: two int32s, and any two values none of which needs ToPrimitive,
    /// inline (`ops.rs`); an object against a primitive through the handler, which jumps itself.
    fn loose_eq(&mut self, i: &Ins, neg: bool) {
        let x = self.bits(i.a());
        let y = self.bits(i.b());
        let (prim, slow, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let taken = self.b.append_block_param(join, I8);
        // ToPrimitive is needed for one object against a primitive that is not undefined or null.
        let ox = self.is_object(x);
        let oy = self.is_object(y);
        let one = self.b.ins().bxor(ox, oy);
        let nil = |s: &mut Self, v: ir::Value| {
            let u = s.b.ins().icmp_imm_u(IntCC::Equal, v, Value::UNDEFINED.bits() as i64);
            let n = s.b.ins().icmp_imm_u(IntCC::Equal, v, Value::NULL.bits() as i64);
            s.b.ins().bor(u, n)
        };
        let nx = nil(self, x);
        let ny = nil(self, y);
        let some_nil = self.b.ins().bor(nx, ny);
        let no_nil = self.b.ins().bxor_imm_s(some_nil, 1);
        let needs = self.b.ins().band(one, no_nil);
        self.b.ins().brif(needs, slow, &[], prim, &[]);
        self.b.switch_to_block(prim);
        let r = self.call_fn(vmj::loose_eq_primitive as *const () as usize, &[I64, I64], Some(I32), &[x, y]).unwrap();
        let eq = self.b.ins().icmp_imm_u(IntCC::NotEqual, r, 0);
        let t = if neg { self.b.ins().bxor_imm_s(eq, 1) } else { eq };
        self.b.ins().jump(join, &[t.into()]);
        let before = self.reps.clone();
        self.b.switch_to_block(slow);
        let r = self.step_vm(i);
        let t = self.b.ins().icmp_imm_u(IntCC::Equal, r, i.target.unwrap() as i64);
        self.b.ins().jump(join, &[t.into()]);
        self.reps = before;
        self.b.switch_to_block(join);
        self.branch(taken, false);
    }

    /// `ToDense A B`: nothing when R[A] is an array of the kind already (an array literal of
    /// doubles the VM has just made dense, a Mat4's own array), else `dense::make`.
    fn to_dense(&mut self, i: &Ins) {
        let x = self.bits(i.a());
        let int = i.b() == 1;
        let (objb, call, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], done, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
        let want = Self::kind_word(kinds::ARRAY, if int { kinds::DENSE_I32 } else { kinds::DENSE_F64 });
        let already = self.b.ins().icmp_imm_u(IntCC::Equal, kind, want as i64);
        self.b.ins().brif(already, done, &[], call, &[]);
        self.b.switch_to_block(call);
        let mode = self.k32(int as i64);
        self.call_fn(vmj::to_dense as *const () as usize, &[I64, I32], None, &[x, mode]);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
    }

    /// A call of a typed array's builtin in a form of its own (`plan::natives`), its window stored:
    /// when the callee R[A] is the builtin (its `Native::f`) and the VM's lean form takes the
    /// operands (`vmj::typed_from`, `typed_set`, `array_from`), or for `new T(n)` the array made
    /// inline, what the call leaves (R[A] its result, the callee released; a `new`'s R[A+3] and
    /// R[C] undefined, as `construct` leaves them) and `CALL_DONE`; anything else jumps to
    /// `generic` before anything was done. The fuel mode sends every third to `generic`.
    fn native_call(&mut self, i: &Ins, call: NativeCall, generic: Block) -> ir::Value {
        let a = i.a();
        let f = self.load_slot(a);
        let next = |s: &mut Self, ok: ir::Value| {
            let b = s.b.create_block();
            s.b.ins().brif(ok, b, &[], generic, &[]);
            s.b.switch_to_block(b);
        };
        let obj = self.is_object(f);
        let obj = self.guard(obj);
        next(self, obj);
        let fp = self.ptr(f);
        let kind = self.b.ins().uload8(I32, mem(), fp, layout::KIND);
        let native = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::NATIVE as i64);
        next(self, native);
        let nf = self.b.ins().load(I64, mem(), fp, layout::NATIVE_F);
        let done = self.k32(vmj::CALL_DONE as i64);
        match call {
            NativeCall::From(typed, array) => {
                let (other, made) = (self.b.create_block(), self.b.create_block());
                let result = self.b.append_block_param(made, I64);
                let this = self.load_slot(a + 3);
                let src = self.load_slot(a + 4);
                for (k, (want, lean)) in [(typed, vmj::typed_from as *const () as usize), (array, vmj::array_from as *const () as usize)].into_iter().enumerate() {
                    let miss = if k == 0 { other } else { generic };
                    if want == 0 {
                        self.b.ins().jump(miss, &[]);
                    } else {
                        let (yes, got) = (self.b.create_block(), self.b.create_block());
                        let is = self.b.ins().icmp_imm_u(IntCC::Equal, nf, want as i64);
                        self.b.ins().brif(is, yes, &[], miss, &[]);
                        self.b.switch_to_block(yes);
                        let r = self.call_fn(lean, &[I64, I64], Some(I64), &[this, src]).unwrap();
                        let ok = self.b.ins().icmp_imm_u(IntCC::NotEqual, r, 0);
                        self.b.ins().brif(ok, got, &[], generic, &[]);
                        self.b.switch_to_block(got);
                        self.b.ins().jump(made, &[r.into()]);
                    }
                    if k == 0 {
                        self.b.switch_to_block(other);
                    }
                }
                self.b.switch_to_block(made);
                self.set_frame(a, result);
            }
            NativeCall::Set(want) => {
                let is = self.b.ins().icmp_imm_u(IntCC::Equal, nf, want as i64);
                next(self, is);
                let this = self.load_slot(a + 3);
                let src = self.load_slot(a + 4);
                let r = self.call_fn(vmj::typed_set as *const () as usize, &[I64, I64], Some(I32), &[this, src]).unwrap();
                next(self, r);
                let undef = self.k64(Value::UNDEFINED.bits());
                self.set_frame(a, undef);
            }
            NativeCall::NewTyped { f: want, elem, len } => {
                let is = self.b.ins().icmp_imm_u(IntCC::Equal, nf, want as i64);
                next(self, is);
                let bytes = len.filter(|n| *n >= 0 && *n as usize * elem.size() <= layout::TYPED_OWN_MAX).map(|n| n as usize * elem.size());
                let t = match bytes {
                    // Its length known: the cell off the free list of its size class, its
                    // fields and its zeroed bytes stored here (`typedarray::new_own`).
                    Some(bytes) => {
                        let at = self.k64(vmj::typed_shape_at(elem) as u64);
                        let shape = self.b.ins().load(I64, mem(), at, 0);
                        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, shape, 0);
                        next(self, some);
                        let cell = self.pop_cell(layout::TYPED_HEAD + bytes, generic);
                        let hdr = self.k64(vmj::header_word(kinds::TYPED, elem as u8, kinds::TYPED_OWN_BYTES, 0));
                        self.b.ins().store(mem(), hdr, cell, 0);
                        self.b.ins().store(mem(), shape, cell, layout::SHAPE);
                        let zero = self.k64(0);
                        self.b.ins().store(mem(), zero, cell, layout::EXTRA);
                        let data = self.b.ins().iadd_imm_s(cell, layout::TYPED_HEAD as i64);
                        self.b.ins().store(mem(), data, cell, layout::TYPED_DATA);
                        // `len` and `offset` (0) as one word.
                        let lw = self.k64(len.unwrap() as u32 as u64);
                        self.b.ins().store(mem(), lw, cell, layout::TYPED_LEN);
                        let undef = self.k64(Value::UNDEFINED.bits());
                        self.b.ins().store(mem(), undef, cell, layout::TYPED_BUFFER);
                        // The bytes, a word at a time: the cell has room for them rounded up.
                        for w in 0..bytes.div_ceil(8) {
                            self.b.ins().store(mem(), zero, cell, (layout::TYPED_HEAD + 8 * w) as i32);
                        }
                        self.object_value(cell)
                    }
                    None => {
                        let e = self.k32(elem as i64);
                        let n = self.load_slot(a + 4);
                        let r = self.call_fn(vmj::typed_new as *const () as usize, &[I32, I64], Some(I64), &[e, n]).unwrap();
                        let ok = self.b.ins().icmp_imm_u(IntCC::NotEqual, r, 0);
                        next(self, ok);
                        r
                    }
                };
                // As `construct` leaves a native constructor's window: the new target and the save
                // register undefined, the result in R[A].
                let undef = self.k64(Value::UNDEFINED.bits());
                self.set_frame(a + 3, undef);
                self.set_frame(i.c(), undef);
                self.set_frame(a, t);
            }
        }
        done
    }

    /// A `Math` call compiled code computes itself (`plan::intrinsics`): when the callee is the
    /// builtin and every argument a number, the result is stored to R[A] (the builtin's
    /// `Handle::number`) and the call is done; otherwise `generic`.
    fn intrinsic(&mut self, i: &Ins, m: Intrinsic, done: Block, generic: Block) {
        let a = i.a();
        let f = self.bits(a);
        let (objb, nativeb, argsb) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let obj = self.is_object(f);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], generic, &[]);
        self.b.switch_to_block(objb);
        let fp = self.ptr(f);
        let kind = self.b.ins().uload8(I32, mem(), fp, layout::KIND);
        let is_native = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::NATIVE as i64);
        self.b.ins().brif(is_native, nativeb, &[], generic, &[]);
        self.b.switch_to_block(nativeb);
        let nf = self.b.ins().load(I64, mem(), fp, layout::NATIVE_F);
        let same = self.b.ins().icmp_imm_u(IntCC::Equal, nf, m.native as i64);
        self.b.ins().brif(same, argsb, &[], generic, &[]);
        self.b.switch_to_block(argsb);
        let mut xs = Vec::new();
        for j in 0..m.f.arity() {
            let r = a + 4 + j;
            let x = match self.reps[r] {
                Rep::Float => self.b.use_var(self.vf[r]),
                Rep::Int => {
                    let n = self.b.use_var(self.vi[r]);
                    self.b.ins().fcvt_from_sint(F64, n)
                }
                _ => {
                    let v = self.bits(r);
                    self.number_or(v, generic)
                }
            };
            xs.push(x);
        }
        let x = xs[0];
        let r = match m.f {
            MathFn::Sqrt => self.b.ins().sqrt(x),
            MathFn::Abs => self.b.ins().fabs(x),
            MathFn::Floor => self.b.ins().floor(x),
            MathFn::Ceil => self.b.ins().ceil(x),
            MathFn::Trunc => self.b.ins().trunc(x),
            MathFn::Round => {
                // `builtins/math.rs`: floor, up from a half, -0 for -0.5 <= x < 0.
                let r = self.b.ins().floor(x);
                let d = self.b.ins().fsub(x, r);
                let half = self.b.ins().f64const(0.5);
                let up = self.b.ins().fcmp(FloatCC::GreaterThanOrEqual, d, half);
                let one = self.b.ins().f64const(1.0);
                let r1 = self.b.ins().fadd(r, one);
                let r = self.b.ins().select(up, r1, r);
                let zero = self.b.ins().f64const(0.0);
                let is_zero = self.b.ins().fcmp(FloatCC::Equal, r, zero);
                let neg = self.b.ins().fcmp(FloatCC::LessThan, x, zero);
                let negz = self.b.ins().band(is_zero, neg);
                let mz = self.b.ins().f64const(-0.0);
                self.b.ins().select(negz, mz, r)
            }
            MathFn::Sign => {
                let zero = self.b.ins().f64const(0.0);
                let one = self.b.ins().f64const(1.0);
                let minus = self.b.ins().f64const(-1.0);
                let pos = self.b.ins().fcmp(FloatCC::GreaterThan, x, zero);
                let neg = self.b.ins().fcmp(FloatCC::LessThan, x, zero);
                let r = self.b.ins().select(neg, minus, x);
                self.b.ins().select(pos, one, r)
            }
            // IEEE minimum / maximum: NaN if either is, -0 below +0, as the builtins' loops.
            MathFn::Min => self.b.ins().fmin(x, xs[1]),
            MathFn::Max => self.b.ins().fmax(x, xs[1]),
            MathFn::Sin => self.call_fn(self.fns.sin, &[F64], Some(F64), &[x]).unwrap(),
            MathFn::Cos => self.call_fn(self.fns.cos, &[F64], Some(F64), &[x]).unwrap(),
        };
        let r = self.canonical(r);
        let v = self.b.ins().bitcast(I64, MemFlagsData::new(), r);
        // The result replaces the callee, as `call` sets it.
        self.set_frame(a, v);
        self.b.ins().jump(done, &[]);
    }

    /// The double a number value is (an int32 converted), else a jump to `slow`.
    fn number_or(&mut self, v: ir::Value, slow: Block) -> ir::Value {
        let (dbl, other, int, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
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
        let n = self.b.ins().ireduce(I32, v);
        let f = self.b.ins().fcvt_from_sint(F64, n);
        self.b.ins().jump(join, &[f.into()]);
        self.b.switch_to_block(join);
        res
    }

    /// The bits of the right operand of an arithmetic or compare instruction.
    fn rhs_bits(&mut self, i: &Ins, rhs: Rhs, at: usize) -> ir::Value {
        match rhs {
            Rhs::Reg => self.bits(at),
            Rhs::K => self.k64(self.p.k[at].bits()),
            Rhs::Imm => self.k64(Value::int(opcode::sc(i.w)).bits()),
        }
    }

    /// `Add` / `Sub` / `Mul` (and with a constant or an immediate) on any values: two int32s with
    /// no overflow (and, for a product, no -0) as an int32, two numbers as a double
    /// (`numbers.rs`), anything else through the handler (a string, ToPrimitive).
    fn arith(&mut self, i: &Ins, op: AOp, rhs: Rhs) {
        let x = self.bits(i.b());
        let y = self.rhs_bits(i, rhs, i.c());
        let (intb, dbl, slow, fast, join) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let res = self.b.append_block_param(join, I64);
        let fres = self.b.append_block_param(fast, I64);
        let both = self.b.ins().band(x, y);
        let both = self.is_int(both);
        // A quotient is always a double.
        let both = if op == AOp::Div { self.b.ins().iconst(I8, 0) } else { both };
        self.b.ins().brif(both, intb, &[], dbl, &[]);
        self.b.switch_to_block(intb);
        let (xi, yi) = (self.b.ins().ireduce(I32, x), self.b.ins().ireduce(I32, y));
        let okb = self.b.create_block();
        let (r, bad) = match op {
            AOp::Div => (xi, self.b.ins().iconst(I8, 1)),
            AOp::Add => self.b.ins().sadd_overflow(xi, yi),
            AOp::Sub => self.b.ins().ssub_overflow(xi, yi),
            AOp::Mul => {
                let xl = self.b.ins().sextend(I64, xi);
                let yl = self.b.ins().sextend(I64, yi);
                let p = self.b.ins().imul(xl, yl);
                let r = self.b.ins().ireduce(I32, p);
                let back = self.b.ins().sextend(I64, r);
                let wide = self.b.ins().icmp(IntCC::NotEqual, back, p);
                // A zero product with a negative factor is -0, which is not an int32.
                let zero = self.b.ins().icmp_imm_s(IntCC::Equal, p, 0);
                let or = self.b.ins().bor(xi, yi);
                let neg = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, or, 0);
                let minus_zero = self.b.ins().band(zero, neg);
                (r, self.b.ins().bor(wide, minus_zero))
            }
        };
        self.b.ins().brif(bad, dbl, &[], okb, &[]);
        self.b.switch_to_block(okb);
        let v = self.box_int(r);
        self.b.ins().jump(fast, &[v.into()]);
        self.b.switch_to_block(dbl);
        let fx = self.number_or(x, slow);
        let fy = self.number_or(y, slow);
        let r = match op {
            AOp::Add => self.b.ins().fadd(fx, fy),
            AOp::Sub => self.b.ins().fsub(fx, fy),
            AOp::Mul => self.b.ins().fmul(fx, fy),
            AOp::Div => self.b.ins().fdiv(fx, fy),
        };
        let v = self.b.ins().bitcast(I64, MemFlagsData::new(), r);
        self.b.ins().jump(fast, &[v.into()]);

        let loaded = self.expect(i).0.rep[i.a()] == Rep::Loaded;
        let before = self.reps.clone();
        self.b.switch_to_block(slow);
        self.step_vm(i);
        let r = self.load_slot(i.a());
        self.b.ins().jump(join, &[r.into()]);
        self.reps = before;

        self.b.switch_to_block(fast);
        if loaded {
            // A sum that could have been a string is the frame's: so is this number.
            self.set_frame(i.a(), fres);
        }
        self.b.ins().jump(join, &[fres.into()]);
        self.b.switch_to_block(join);
        self.set(i.a(), if loaded { Rep::Loaded } else { Rep::Boxed }, res);
    }

    /// `-x` on any value (`op_neg`): an int32 but 0 and the least as an int32, a number as a
    /// double, anything else through the handler.
    fn neg(&mut self, i: &Ins) {
        let x = self.bits(i.b());
        let (intb, okb, dbl, slow, join) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let res = self.b.append_block_param(join, I64);
        let is_int = self.is_int(x);
        self.b.ins().brif(is_int, intb, &[], dbl, &[]);
        self.b.switch_to_block(intb);
        let n = self.b.ins().ireduce(I32, x);
        let zero = self.b.ins().icmp_imm_s(IntCC::Equal, n, 0);
        let min = self.b.ins().icmp_imm_s(IntCC::Equal, n, i32::MIN as i64);
        let bad = self.b.ins().bor(zero, min);
        self.b.ins().brif(bad, dbl, &[], okb, &[]);
        self.b.switch_to_block(okb);
        let m = self.b.ins().ineg(n);
        let v = self.box_int(m);
        // A result that may be a BigInt (`-x` of one) is the frame's: so is a number here.
        let loaded = self.expect(i).0.rep[i.a()] == Rep::Loaded;
        let fast = self.b.create_block();
        let fres = self.b.append_block_param(fast, I64);
        self.b.ins().jump(fast, &[v.into()]);
        self.b.switch_to_block(dbl);
        let f = self.number_or(x, slow);
        let f = self.b.ins().fneg(f);
        let v = self.b.ins().bitcast(I64, MemFlagsData::new(), f);
        self.b.ins().jump(fast, &[v.into()]);
        let before = self.reps.clone();
        self.b.switch_to_block(slow);
        self.step_vm(i);
        let r = self.load_slot(i.a());
        self.b.ins().jump(join, &[r.into()]);
        self.reps = before;
        self.b.switch_to_block(fast);
        if loaded {
            self.set_frame(i.a(), fres);
        }
        self.b.ins().jump(join, &[fres.into()]);
        self.b.switch_to_block(join);
        self.set(i.a(), if loaded { Rep::Loaded } else { Rep::Boxed }, res);
    }

    /// `JLt` ... `JNGeK` on any values: two int32s or two numbers inline (`lt`, `le`), anything
    /// else through the handler, which jumps itself.
    fn cmp(&mut self, i: &Ins, j: Jcc) {
        let x = self.bits(i.a());
        let y = if j.k { self.k64(self.p.k[i.b()].bits()) } else { self.bits(i.b()) };
        let (x, y) = if j.swap { (y, x) } else { (x, y) };
        let (intb, dbl, slow, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let taken = self.b.append_block_param(join, I8);
        let both = self.b.ins().band(x, y);
        let both = self.is_int(both);
        self.b.ins().brif(both, intb, &[], dbl, &[]);
        self.b.switch_to_block(intb);
        let (xi, yi) = (self.b.ins().ireduce(I32, x), self.b.ins().ireduce(I32, y));
        let cc = if j.cc == Cc::Lt { IntCC::SignedLessThan } else { IntCC::SignedLessThanOrEqual };
        let t = self.b.ins().icmp(cc, xi, yi);
        let t = if j.neg { self.b.ins().bxor_imm_s(t, 1) } else { t };
        self.b.ins().jump(join, &[t.into()]);
        self.b.switch_to_block(dbl);
        let fx = self.number_or(x, slow);
        let fy = self.number_or(y, slow);
        let cc = if j.cc == Cc::Lt { FloatCC::LessThan } else { FloatCC::LessThanOrEqual };
        let t = self.b.ins().fcmp(cc, fx, fy);
        let t = if j.neg { self.b.ins().bxor_imm_s(t, 1) } else { t };
        self.b.ins().jump(join, &[t.into()]);
        let before = self.reps.clone();
        self.b.switch_to_block(slow);
        let r = self.step_vm(i);
        let t = self.b.ins().icmp_imm_u(IntCC::Equal, r, i.target.unwrap() as i64);
        self.b.ins().jump(join, &[t.into()]);
        self.reps = before;
        self.b.switch_to_block(join);
        self.branch(taken, false);
    }

    /// `NewSelf A B C` with its window stored: the instance made inline when the constructor's proto
    /// caches it and the cache holds for this closure (`func::new_this`'s fast path: the closure's
    /// shape, its `prototype` the one the instance's shape was made for, still a prototype), then
    /// the constructor entered (`vmj::enter_new`): the call's status. Anything else jumps to
    /// `generic` before it has done anything. The instance's count is 2 (R[C], `this`); the
    /// prototype gets the count its instances hold (`Shape::counted`: every cached instance shape
    /// has one); a constructor that reads its new target (`NEW_TARGET`) finds the callee in the VM.
    fn new_inline(&mut self, i: &Ins, pcp: ir::Value, generic: Block) -> ir::Value {
        let (a, c) = (i.a(), i.c());
        let f = self.load_slot(a);
        let next = |s: &mut Self, ok: ir::Value| {
            let b = s.b.create_block();
            s.b.ins().brif(ok, b, &[], generic, &[]);
            s.b.switch_to_block(b);
        };
        let obj = self.is_object(f);
        next(self, obj);
        let fp = self.ptr(f);
        let kind = self.b.ins().uload8(I32, mem(), fp, layout::KIND);
        let closure = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::CLOSURE as i64);
        next(self, closure);
        let p = self.b.ins().load(I64, mem(), fp, layout::CLOSURE_PROTO);
        let fl = self.b.ins().uload8(I32, mem(), p, layout::PROTO_FLAGS);
        let m = self.b.ins().band_imm_u(fl, (vmj::flags::CTOR | vmj::flags::DERIVED | vmj::flags::FORWARD) as i64);
        let plain = self.b.ins().icmp_imm_u(IntCC::Equal, m, vmj::flags::CTOR as i64);
        next(self, plain);
        let free = self.b.ins().load(I64, mem(), p, layout::PROTO_INST_FREE);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, free, 0);
        next(self, some);
        let fs = self.b.ins().load(I64, mem(), p, layout::PROTO_INST_FN_SHAPE);
        let cs = self.b.ins().load(I64, mem(), fp, layout::SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, fs, cs);
        next(self, same);
        let slot = self.b.ins().uload32(mem(), p, layout::PROTO_INST_PROTO_SLOT);
        let extra = self.b.ins().load(I64, mem(), fp, layout::EXTRA);
        let off = self.b.ins().ishl_imm_u(slot, 3);
        let at = self.b.ins().iadd(extra, off);
        let pv = self.b.ins().load(I64, mem(), at, 0);
        let pobj = self.is_object(pv);
        next(self, pobj);
        let pp = self.ptr(pv);
        let shape = self.b.ins().load(I64, mem(), p, layout::PROTO_INST_SHAPE);
        let sp = self.b.ins().load(I64, mem(), shape, layout::SHAPE_PROTO);
        let made_for = self.b.ins().icmp(IntCC::Equal, sp, pp);
        next(self, made_for);
        let ps = self.b.ins().load(I64, mem(), pp, layout::SHAPE);
        let marked = self.b.ins().uload8(I32, mem(), ps, layout::SHAPE_IS_PROTO);
        let marked = self.b.ins().icmp_imm_u(IntCC::NotEqual, marked, 0);
        next(self, marked);
        // The cell, off the free list of its size class.
        let cell = self.b.ins().load(I64, mem(), free, 0);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, cell, 0);
        let some = self.guard(some);
        next(self, some);
        let link = self.b.ins().load(I64, mem(), cell, layout::FREE_NEXT);
        self.b.ins().store(mem(), link, free, 0);
        if let Some(n) = vmj::alloc_counter() {
            let at = self.k64(n as u64);
            let n = self.b.ins().load(I64, mem(), at, 0);
            let n = self.b.ins().iadd_imm_s(n, 1);
            self.b.ins().store(mem(), n, at, 0);
        }
        let hdr = self.k64(vmj::header_word(kinds::OBJECT, 0, 0, 0) + 1);
        self.b.ins().store(mem(), hdr, cell, 0);
        self.b.ins().store(mem(), shape, cell, layout::SHAPE);
        let zero = self.k64(0);
        self.b.ins().store(mem(), zero, cell, layout::EXTRA);
        // A struct's fields: each a zero of its kind.
        let nz = self.b.ins().uload32(mem(), p, layout::PROTO_INST_NZEROS);
        let zs = self.b.ins().load(I64, mem(), p, layout::PROTO_INST_ZEROS);
        let (head, body, out) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let k = self.b.append_block_param(head, I64);
        self.b.ins().jump(head, &[zero.into()]);
        self.b.switch_to_block(head);
        let more = self.b.ins().icmp(IntCC::UnsignedLessThan, k, nz);
        self.b.ins().brif(more, body, &[], out, &[]);
        self.b.switch_to_block(body);
        let off = self.b.ins().ishl_imm_u(k, 3);
        let from = self.b.ins().iadd(zs, off);
        let z = self.b.ins().load(I64, mem(), from, 0);
        let to = self.b.ins().iadd(cell, off);
        self.b.ins().store(mem(), z, to, layout::INLINE);
        let k1 = self.b.ins().iadd_imm_s(k, 1);
        self.b.ins().jump(head, &[k1.into()]);
        self.b.switch_to_block(out);
        // The prototype's count, which every instance of a counted shape holds.
        let rc = self.b.ins().load(I32, mem(), pp, layout::RC);
        let rc = self.b.ins().iadd_imm_s(rc, 1);
        self.b.ins().store(mem(), rc, pp, layout::RC);
        let this = self.object_value(cell);
        self.set_frame(c, this);
        self.set_frame(a + 3, this);
        // The new target, for a constructor whose first instruction takes it.
        let wants = self.b.ins().band_imm_u(fl, vmj::flags::NEW_TARGET as i64);
        let (give, enter) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(wants, give, &[], enter, &[]);
        self.b.switch_to_block(give);
        let rc = self.b.ins().load(I32, mem(), fp, layout::RC);
        let rc = self.b.ins().iadd_imm_s(rc, 1);
        self.b.ins().store(mem(), rc, fp, layout::RC);
        let old = self.b.ins().load(I64, mem(), self.vm, layout::VM_NEW_TARGET);
        self.b.ins().store(mem(), f, self.vm, layout::VM_NEW_TARGET);
        self.release_if_heap(old);
        self.b.ins().jump(enter, &[]);
        self.b.switch_to_block(enter);
        let (via_vm, after) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(via_vm);
        let status = self.b.append_block_param(after, I32);
        let r = self.direct_call(i, fp, pcp, false, via_vm);
        self.b.ins().jump(after, &[r.into()]);
        self.b.switch_to_block(via_vm);
        let (vm, base) = (self.vm, self.base);
        let r = self.call_fn(vmj::enter_new as *const () as usize, &[I64, I64, I64], Some(I32), &[vm, base, pcp]).unwrap();
        self.b.ins().jump(after, &[r.into()]);
        self.b.switch_to_block(after);
        status
    }

    /// `Ret A` / `RetUndef` made here (`JIT_DONE`): the result (R[A], whose count moves out of the
    /// frame when the frame holds it; undefined) is written over the callee in its slot, whose count
    /// is the caller's to give back (the VM's, or none: a direct call's), and the registers compiled
    /// code may have left a heap value in (`Plan::heap`: `this` and the parameters among them) are
    /// released, as `op_ret` releases them; the rest of the window is the caller's
    /// (`calls::release_window`). Each return jumps to the one block that does it
    /// (`fill_ret_block`), with its result and its index: up to 8 such registers inline there,
    /// more through the VM's loop over their list (`vmj::release_list`).
    fn ret_done(&mut self, i: &Ins) {
        let v = if i.class == Class::Ret {
            let a = i.a();
            let v = self.bits(a);
            if self.reps[a].in_frame() {
                let undef = self.k64(Value::UNDEFINED.bits());
                self.b.ins().store(mem(), undef, self.base, (8 * a) as i32);
            }
            v
        } else {
            self.k64(Value::UNDEFINED.bits())
        };
        let pc = self.k32((i.pc as u32 | tsundere_core::object::JIT_DONE) as i64);
        let block = match self.ret_block {
            Some(b) => b,
            None => {
                let b = self.b.create_block();
                // Laid out after the function's other code: it runs once per call, and in
                // the middle of the code it moves the loops (`intloop`'s, by 14 % of its cycles).
                self.b.set_cold_block(b);
                self.b.append_block_param(b, I64);
                self.b.append_block_param(b, I32);
                self.ret_block = Some(b);
                b
            }
        };
        self.b.ins().jump(block, &[v.into(), pc.into()]);
    }

    /// The returns' block (`ret_done`), once every return jumps to it: the result in the callee
    /// slot, the registers released, then the return. The result is stored first: what computes it
    /// then runs before the releases, so nothing it reads lives across their calls of the VM (in a
    /// small function, that kept its parameters in registers the function had to save and restore).
    fn fill_ret_block(&mut self) {
        let Some(block) = self.ret_block else { return };
        self.b.switch_to_block(block);
        let (v, pc) = (self.b.block_params(block)[0], self.b.block_params(block)[1]);
        self.b.ins().store(mem(), v, self.base, -24);
        let regs: Vec<usize> = (0..self.reps.len()).filter(|&r| self.plan.heap.has(r)).collect();
        if regs.len() <= 8 {
            for r in regs {
                let x = self.load_slot(r);
                let heap = self.is_heap(x);
                let (rel, cont) = (self.b.create_block(), self.b.create_block());
                self.b.ins().brif(heap, rel, &[], cont, &[]);
                self.b.switch_to_block(rel);
                let undef = self.k64(Value::UNDEFINED.bits());
                self.b.ins().store(mem(), undef, self.base, (8 * r) as i32);
                self.decref_inline(x);
                self.b.ins().jump(cont, &[]);
                self.b.switch_to_block(cont);
            }
        } else {
            // The list lives as long as the code (a compiled function is never freed).
            let list: &'static [u8] = Box::leak(regs.iter().map(|&r| r as u8).collect::<Vec<u8>>().into_boxed_slice());
            let (at, n) = (self.k64(list.as_ptr() as u64), self.k64(list.len() as u64));
            let base = self.base;
            self.call_fn(vmj::release_list as *const () as usize, &[I64, I64, I64], None, &[base, at, n]);
        }
        self.b.ins().return_(&[pc]);
    }

    /// `NewStruct A B C` (`calls::new_struct`): the callee a closure of the constructor the
    /// instruction names (a function of the module, whose fields are known here), each number
    /// field's argument a number, then the arrays of the dense fields made dense (`to_dense`), the
    /// instance made inline as `new_inline` makes it (the constructor's cached instance shape, its
    /// prototype the one that shape was made for, a cell off its free list) and its fields stored:
    /// R[C] holds it, a reference's count moved out of the window. Any other callee, a number
    /// field given no number, miss before anything is done (the `new` as written); an empty cache
    /// or free list goes to the VM's `new_struct`, which makes it or misses, and so does every
    /// third pass in the fuel mode.
    fn new_struct(&mut self, i: &Ins, edges: &Edges) {
        use tsundere_core::vm::Ty;
        let (a, n, c) = (i.a(), i.b(), i.c());
        let (map, dense) = (self.p.code[i.pc + 2], self.p.code[i.pc + 3]);
        let q = vmj::module_proto(self.p, self.p.code[i.pc + 1] as usize);
        // SAFETY: the verifier proved the function a struct class's constructor of the module.
        let field_kinds: Vec<Ty> = unsafe { (*q).struct_fields.iter().map(|f| f.1).collect() };
        let arg = |j: usize| -> Option<usize> {
            let x = (map >> (4 * j)) & 0xF;
            (x != tsundere_core::interp::NEW_STRUCT_NONE).then_some(a + 4 + x as usize)
        };
        let f = self.bits(a);
        // The plan reads every argument (`plan::step`).
        let vals: Vec<ir::Value> = (a + 4..a + 4 + n).map(|r| self.bits(r)).collect();
        let val = |r: usize| vals[r - a - 4];
        let before = self.reps.clone();
        let (missb, slow, hitb) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let next = |s: &mut Self, ok: ir::Value, other: Block| {
            let b = s.b.create_block();
            s.b.ins().brif(ok, b, &[], other, &[]);
            s.b.switch_to_block(b);
        };
        // The callee: a closure of the constructor.
        let obj = self.is_object(f);
        next(self, obj, missb);
        let fp = self.ptr(f);
        let kind = self.b.ins().uload8(I32, mem(), fp, layout::KIND);
        let closure = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::CLOSURE as i64);
        next(self, closure, missb);
        let p = self.b.ins().load(I64, mem(), fp, layout::CLOSURE_PROTO);
        let same = self.b.ins().icmp_imm_u(IntCC::Equal, p, q as i64);
        next(self, same, missb);
        // A number field's argument is a number (compiled ones are).
        for (j, k) in field_kinds.iter().enumerate() {
            if let Some(r) = arg(j)
                && *k != Ty::Dyn
                && !matches!(self.reps[r], Rep::Int | Rep::Float)
            {
                let v = val(r);
                let (int, dbl) = (self.is_int(v), self.is_double(v));
                let num = self.b.ins().bor(int, dbl);
                next(self, num, missb);
            }
        }
        // The arrays of the dense fields, made dense as the constructor's store makes them.
        for (j, k) in field_kinds.iter().enumerate() {
            let d = (dense >> (2 * j)) & 3;
            if let (Some(r), true, Ty::Dyn) = (arg(j), d != 0, k) {
                let v = val(r);
                let (objb, call, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
                let obj = self.is_object(v);
                self.b.ins().brif(obj, objb, &[], done, &[]);
                self.b.switch_to_block(objb);
                let xp = self.ptr(v);
                let word = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
                let want = Self::kind_word(kinds::ARRAY, if d == 2 { kinds::DENSE_I32 } else { kinds::DENSE_F64 });
                let already = self.b.ins().icmp_imm_u(IntCC::Equal, word, want as i64);
                self.b.ins().brif(already, done, &[], call, &[]);
                self.b.switch_to_block(call);
                let mode = self.k32((d == 2) as i64);
                self.call_fn(vmj::to_dense as *const () as usize, &[I64, I32], None, &[v, mode]);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
            }
        }
        // The instance, as `func::new_this`'s fast path makes it (`new_inline`'s checks).
        let qv = self.k64(q as u64);
        let free = self.b.ins().load(I64, mem(), qv, layout::PROTO_INST_FREE);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, free, 0);
        next(self, some, slow);
        let fs = self.b.ins().load(I64, mem(), qv, layout::PROTO_INST_FN_SHAPE);
        let cs = self.b.ins().load(I64, mem(), fp, layout::SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, fs, cs);
        next(self, same, slow);
        let slot = self.b.ins().uload32(mem(), qv, layout::PROTO_INST_PROTO_SLOT);
        let extra = self.b.ins().load(I64, mem(), fp, layout::EXTRA);
        let off = self.b.ins().ishl_imm_u(slot, 3);
        let at = self.b.ins().iadd(extra, off);
        let pv = self.b.ins().load(I64, mem(), at, 0);
        let pobj = self.is_object(pv);
        next(self, pobj, slow);
        let pp = self.ptr(pv);
        let shape = self.b.ins().load(I64, mem(), qv, layout::PROTO_INST_SHAPE);
        let sp = self.b.ins().load(I64, mem(), shape, layout::SHAPE_PROTO);
        let made_for = self.b.ins().icmp(IntCC::Equal, sp, pp);
        next(self, made_for, slow);
        let ps = self.b.ins().load(I64, mem(), pp, layout::SHAPE);
        let marked = self.b.ins().uload8(I32, mem(), ps, layout::SHAPE_IS_PROTO);
        let marked = self.b.ins().icmp_imm_u(IntCC::NotEqual, marked, 0);
        next(self, marked, slow);
        let cell = self.b.ins().load(I64, mem(), free, 0);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, cell, 0);
        let some = self.guard(some);
        next(self, some, slow);
        let link = self.b.ins().load(I64, mem(), cell, layout::FREE_NEXT);
        self.b.ins().store(mem(), link, free, 0);
        if let Some(cnt) = vmj::alloc_counter() {
            let at = self.k64(cnt as u64);
            let x = self.b.ins().load(I64, mem(), at, 0);
            let x = self.b.ins().iadd_imm_s(x, 1);
            self.b.ins().store(mem(), x, at, 0);
        }
        let hdr = self.k64(vmj::header_word(kinds::OBJECT, 0, 0, 0));
        self.b.ins().store(mem(), hdr, cell, 0);
        self.b.ins().store(mem(), shape, cell, layout::SHAPE);
        let zero = self.k64(0);
        self.b.ins().store(mem(), zero, cell, layout::EXTRA);
        // Each field: its argument as the slot's kind holds it (`structs::value_of_kind`), or its zero.
        for (j, k) in field_kinds.iter().enumerate() {
            let v = match arg(j) {
                None => self.k64(vmj::field_zero(*k)),
                Some(r) => match (*k, self.reps[r]) {
                    (Ty::Dyn, _) => val(r),
                    (Ty::F64, Rep::Float) => val(r),
                    (Ty::F64, Rep::Int) => {
                        let x = self.b.use_var(self.vi[r]);
                        let d = self.b.ins().fcvt_from_sint(F64, x);
                        self.b.ins().bitcast(I64, MemFlagsData::new(), d)
                    }
                    (Ty::F64, _) => {
                        let v = val(r);
                        let is_int = self.is_int(v);
                        let x = self.b.ins().ireduce(I32, v);
                        let d = self.b.ins().fcvt_from_sint(F64, x);
                        let d = self.b.ins().bitcast(I64, MemFlagsData::new(), d);
                        self.b.ins().select(is_int, d, v)
                    }
                    (_, Rep::Int) => val(r),
                    (_, Rep::Float) => {
                        let x = self.b.use_var(self.vf[r]);
                        let n = self.to_int32(x);
                        self.box_int(n)
                    }
                    (_, _) => {
                        let v = val(r);
                        let (intb, dblb, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
                        let res = self.b.append_block_param(join, I64);
                        let is_int = self.is_int(v);
                        self.b.ins().brif(is_int, intb, &[], dblb, &[]);
                        self.b.switch_to_block(intb);
                        self.b.ins().jump(join, &[v.into()]);
                        self.b.switch_to_block(dblb);
                        let d = self.b.ins().bitcast(F64, MemFlagsData::new(), v);
                        let x = self.to_int32(d);
                        let x = self.box_int(x);
                        self.b.ins().jump(join, &[x.into()]);
                        self.b.switch_to_block(join);
                        res
                    }
                },
            };
            self.b.ins().store(mem(), v, cell, layout::INLINE + 8 * j as i32);
        }
        // The prototype's count, which every instance of a counted shape holds.
        let rc = self.b.ins().load(I32, mem(), pp, layout::RC);
        let rc = self.b.ins().iadd_imm_s(rc, 1);
        self.b.ins().store(mem(), rc, pp, layout::RC);
        // A reference's count moved into its field: the window's slot holds undefined.
        let undef = self.k64(Value::UNDEFINED.bits());
        for (j, k) in field_kinds.iter().enumerate() {
            if let (Some(r), Ty::Dyn) = (arg(j), k)
                && self.reps[r].in_frame()
            {
                self.b.ins().store(mem(), undef, self.base, (8 * r) as i32);
            }
        }
        let this = self.object_value(cell);
        self.set_frame(c, this);
        self.b.ins().jump(hitb, &[]);

        // The VM: the window and R[C] as the frame holds them.
        self.b.switch_to_block(slow);
        self.count("new struct through the VM", i.pc);
        let mut regs = vec![a];
        regs.extend(a + 4..a + 4 + n);
        regs.push(c);
        self.spill_many(&regs);
        let (base, pcp) = (self.base, self.code_at(i.pc));
        let r = self.call_fn(vmj::new_struct as *const () as usize, &[I64, I64], Some(I32), &[base, pcp]).unwrap();
        self.b.ins().brif(r, hitb, &[], missb, &[]);

        self.b.switch_to_block(missb);
        self.reps = before.clone();
        let (fall, target) = self.succs();
        self.goto_as(target, edges.1.as_ref().unwrap());

        self.b.switch_to_block(hitb);
        self.reps = before;
        for r in a + 1..self.reps.len() {
            self.reps[r] = Rep::Frame;
        }
        let v = self.load_slot(c);
        self.set(c, Rep::Loaded, v);
        self.goto_as(fall, &edges.0);
    }

    /// `decref` of a heap value inline: its cell is freed by the VM when this was its last count.
    fn decref_inline(&mut self, v: ir::Value) {
        let p = self.ptr(v);
        let rc = self.b.ins().load(I32, mem(), p, layout::RC);
        let rc = self.b.ins().iadd_imm_s(rc, -1);
        self.b.ins().store(mem(), rc, p, layout::RC);
        let (freeb, cont) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(freeb);
        self.b.ins().brif(rc, cont, &[], freeb, &[]);
        self.b.switch_to_block(freeb);
        self.call_fn(vmj::free as *const () as usize, &[I64], None, &[v]);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    /// The call of the closure at `fp` (R[A]'s cell) on the window at R[A], which the frame holds:
    /// its compiled code entered from here, and its return at a `Ret` / `RetUndef` made here as
    /// `op_ret` makes it (the callee's registers released, the result in R[A], the count on the
    /// callee given back). It needs the closure to have compiled code, every parameter given (no
    /// default to fill, no rest to gather: `calls::fill_missing`), room for its registers on the
    /// register stack and on the native stack as `vmj::call` does (`NATIVE_RESERVE`); else `slow`,
    /// where nothing has been done yet. `undef_this`: `Call`'s `this`. What the callee's code
    /// leaves to the interpreter, and what it raises, the VM finishes (`vmj::finish`). The call's
    /// status: `CALL_DONE` or `CALL_THREW`.
    fn direct_call(&mut self, i: &Ins, fp: ir::Value, pcp: ir::Value, undef_this: bool, slow: Block) -> ir::Value {
        let (a, nargs) = (i.a(), i.b());
        let next = |s: &mut Self, ok: ir::Value| {
            let b = s.b.create_block();
            s.b.ins().brif(ok, b, &[], slow, &[]);
            s.b.switch_to_block(b);
        };
        let entry = self.b.ins().load(I64, mem(), fp, layout::CLOSURE_DIRECT);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, entry, 0);
        let some = self.guard(some);
        next(self, some);
        let nparams = self.b.ins().uload8(I32, mem(), fp, layout::HDR_A);
        let given = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, nparams, nargs as i64);
        next(self, given);
        let nregs = self.b.ins().uload8(I64, mem(), fp, layout::HDR_B);
        let nb = self.b.ins().iadd_imm_s(self.base, 8 * (a as i64 + 3));
        let size = self.b.ins().ishl_imm_u(nregs, 3);
        let top = self.b.ins().iadd(nb, size);
        let end = self.b.ins().load(I64, mem(), self.vm, layout::VM_STACK_END);
        let fits = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, top, end);
        next(self, fits);
        let sp = self.b.ins().get_stack_pointer(I64);
        let at = self.k64(vmj::stack_limit_at() as u64);
        let limit = self.b.ins().load(I64, mem(), at, 0);
        let limit = self.b.ins().iadd_imm_s(limit, vmj::STACK_RESERVE as i64);
        let room = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, sp, limit);
        next(self, room);
        // The window's links (raw pointers) and, for `Call`, its `this`.
        let ret = self.k64(vmj::jit_ret() as u64);
        self.set_frame(a + 1, ret);
        let base = self.base;
        self.set_frame(a + 2, base);
        if undef_this {
            let u = self.k64(Value::UNDEFINED.bits());
            self.set_frame(a + 3, u);
        }
        let mut sig = Signature::new(self.call_conv);
        sig.params.extend([AbiParam::new(I64), AbiParam::new(I64)]);
        sig.returns.push(AbiParam::new(I32));
        let sig = self.b.import_signature(sig);
        let vm = self.vm;
        let call = self.b.ins().call_indirect(sig, entry, &[nb, vm]);
        let r = self.b.inst_results(call)[0];
        // The callee's code stopped at its return: the return, here.
        let (retb, done) = (self.b.create_block(), self.b.create_block());
        let finb = self.b.create_block();
        self.b.set_cold_block(finb);
        let status = self.b.append_block_param(done, I32);
        // It made its return itself (`JIT_DONE`): its slots past its parameters that are this
        // frame's registers (dead after the call) or arguments past its parameters are released here
        // (`calls::release_window`).
        let ownb = self.b.create_block();
        let returned = self.b.ins().band_imm_u(r, JIT_DONE as i64);
        let notdone = self.b.create_block();
        // `JIT_LEAVE` (nothing done) has `JIT_DONE`'s bit: the VM runs the constructor (`finish`).
        let left = self.b.ins().icmp_imm_u(IntCC::Equal, r, tsundere_core::object::JIT_LEAVE as i64);
        let own = self.b.create_block();
        self.b.ins().brif(left, finb, &[], own, &[]);
        self.b.switch_to_block(own);
        self.b.ins().brif(returned, ownb, &[], notdone, &[]);
        self.b.switch_to_block(ownb);
        {
            let nparams64 = self.b.ins().uextend(I64, nparams);
            let from = self.b.ins().iadd_imm_s(nparams64, 1);
            // The caller's registers the callee's frame overlaps: up to its own `nregs`.
            let room = self.reps.len().saturating_sub(a + 3) as i64;
            let k = self.k64(room as u64);
            let own = self.b.ins().umin(nregs, k);
            let extra = self.k64(1 + nargs as u64);
            let extra = self.b.ins().umin(extra, nregs);
            let end = self.b.ins().umax(own, extra);
            let (head, body, rel, out) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
            let j = self.b.append_block_param(head, I64);
            self.b.ins().jump(head, &[from.into()]);
            self.b.switch_to_block(head);
            let more = self.b.ins().icmp(IntCC::UnsignedLessThan, j, end);
            self.b.ins().brif(more, body, &[], out, &[]);
            self.b.switch_to_block(body);
            let off = self.b.ins().ishl_imm_u(j, 3);
            let at = self.b.ins().iadd(nb, off);
            let x = self.b.ins().load(I64, mem(), at, 0);
            let j1 = self.b.ins().iadd_imm_s(j, 1);
            let heap = self.is_heap(x);
            self.b.ins().brif(heap, rel, &[], head, &[j1.into()]);
            self.b.switch_to_block(rel);
            let u = self.k64(Value::UNDEFINED.bits());
            self.b.ins().store(mem(), u, at, 0);
            self.decref_inline(x);
            self.b.ins().jump(head, &[j1.into()]);
            self.b.switch_to_block(out);
            // The slot's count on the callee, which its return left to the caller (`JIT_DONE`).
            let f = self.object_value(fp);
            self.decref_inline(f);
            let d = self.k32(vmj::CALL_DONE as i64);
            self.b.ins().jump(done, &[d.into()]);
        }
        self.b.switch_to_block(notdone);
        let code = self.b.ins().load(I64, mem(), fp, layout::CLOSURE_CODE);
        let thrown = self.b.ins().band_imm_u(r, JIT_THROW as i64);
        let ok = self.b.ins().icmp_imm_u(IntCC::Equal, thrown, 0);
        let atb = self.b.create_block();
        self.b.ins().brif(ok, atb, &[], finb, &[]);
        self.b.switch_to_block(atb);
        let r64 = self.b.ins().uextend(I64, r);
        let off = self.b.ins().ishl_imm_u(r64, 2);
        let wat = self.b.ins().iadd(code, off);
        let w = self.b.ins().load(I32, raw(), wat, 0);
        let op = self.b.ins().band_imm_u(w, 0xff);
        let is_ret = self.b.ins().icmp_imm_u(IntCC::Equal, op, vmj::ops::RET as i64);
        let is_undef = self.b.ins().icmp_imm_u(IntCC::Equal, op, vmj::ops::RET_UNDEF as i64);
        let (retv, undefb) = (self.b.create_block(), self.b.create_block());
        let result = self.b.append_block_param(retb, I64);
        let maybe = self.b.create_block();
        self.b.ins().brif(is_ret, retv, &[], maybe, &[]);
        self.b.switch_to_block(maybe);
        self.b.ins().brif(is_undef, undefb, &[], finb, &[]);
        self.b.switch_to_block(undefb);
        let u = self.k64(Value::UNDEFINED.bits());
        self.b.ins().jump(retb, &[u.into()]);
        // `Ret A`: R[A] of the callee leaves with its count.
        self.b.switch_to_block(retv);
        let ra = self.b.ins().ushr_imm_u(w, 8);
        let ra = self.b.ins().band_imm_u(ra, 0xff);
        let ra = self.b.ins().uextend(I64, ra);
        let off = self.b.ins().ishl_imm_u(ra, 3);
        let slot = self.b.ins().iadd(nb, off);
        let v = self.b.ins().load(I64, mem(), slot, 0);
        let u = self.k64(Value::UNDEFINED.bits());
        self.b.ins().store(mem(), u, slot, 0);
        self.b.ins().jump(retb, &[v.into()]);
        // The callee's registers released, as `ret` releases them.
        self.b.switch_to_block(retb);
        let (head, body, rel, out) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let j = self.b.append_block_param(head, I64);
        let zero = self.k64(0);
        self.b.ins().jump(head, &[zero.into()]);
        self.b.switch_to_block(head);
        let more = self.b.ins().icmp(IntCC::UnsignedLessThan, j, nregs);
        self.b.ins().brif(more, body, &[], out, &[]);
        self.b.switch_to_block(body);
        let off = self.b.ins().ishl_imm_u(j, 3);
        let at = self.b.ins().iadd(nb, off);
        let x = self.b.ins().load(I64, mem(), at, 0);
        let j1 = self.b.ins().iadd_imm_s(j, 1);
        let heap = self.is_heap(x);
        self.b.ins().brif(heap, rel, &[], head, &[j1.into()]);
        self.b.switch_to_block(rel);
        let u = self.k64(Value::UNDEFINED.bits());
        self.b.ins().store(mem(), u, at, 0);
        self.decref_inline(x);
        self.b.ins().jump(head, &[j1.into()]);
        self.b.switch_to_block(out);
        // The result replaces the callee, whose count goes.
        let callee = self.load_slot(a);
        self.b.ins().store(mem(), result, self.base, (8 * a) as i32);
        self.decref_inline(callee);
        let d = self.k32(vmj::CALL_DONE as i64);
        self.b.ins().jump(done, &[d.into()]);
        // Anything else: the VM.
        self.b.switch_to_block(finb);
        let (vm, base) = (self.vm, self.base);
        let st = self.call_fn(vmj::finish as *const () as usize, &[I64, I64, I64, I32], Some(I32), &[vm, base, pcp, r]).unwrap();
        self.b.ins().jump(done, &[st.into()]);
        self.b.switch_to_block(done);
        status
    }

    /// `Call` / `CallM` / `New` / `NewSelf`: the window stored, then the VM's call
    /// (`vmj::call`, `vmj::construct`), which leaves the result in R[A]. Everything above R[A]
    /// is dead after it. A call in `Plan::direct` (every `Call`, `CallM`, `CallT` but those of a
    /// `Math` function or a typed array's builtin) is made on a frame above this function's
    /// registers instead (`call_up`).
    fn call(&mut self, i: &Ins) {
        if let Some(d) = self.plan.direct.get(&i.pc).copied() {
            return self.call_up(i, d);
        }
        let a = i.a();
        let nregs = self.reps.len();
        let intrinsic = self.plan.intrinsics.get(&i.pc).copied();
        let done = intrinsic.map(|m| {
            let (done, generic) = (self.b.create_block(), self.b.create_block());
            let before = self.reps.clone();
            self.intrinsic(i, m, done, generic);
            self.reps = before;
            self.b.switch_to_block(generic);
            done
        });
        for r in a..(a + 4 + plan::call_args(i.w, self.p)).min(nregs) {
            self.spill(r);
        }
        if i.class == Class::New {
            self.spill(i.c());
        }
        self.count("call", i.pc);
        let f = if i.class == Class::New { vmj::construct as *const () as usize } else { vmj::call as *const () as usize };
        let pcp = self.code_at(i.pc);
        // A typed array's builtin in a form of its own (`plan::natives`): what it gives, or on to
        // the call.
        let native = self.plan.natives.get(&i.pc).copied().map(|call| {
            let (generic, after) = (self.b.create_block(), self.b.create_block());
            let status = self.b.append_block_param(after, I32);
            let done = self.native_call(i, call, generic);
            self.b.ins().jump(after, &[done.into()]);
            self.b.switch_to_block(generic);
            (after, status)
        });
        let (vm, base) = (self.vm, self.base);
        // `new` makes its instance inline (`new_inline`) and enters the constructor itself
        // (`direct_call`).
        let r = if i.op() == Op::NewSelf {
            let (generic, after) = (self.b.create_block(), self.b.create_block());
            let status = self.b.append_block_param(after, I32);
            let r = self.new_inline(i, pcp, generic);
            self.b.ins().jump(after, &[r.into()]);
            self.b.switch_to_block(generic);
            let r = self.call_fn(f, &[I64, I64, I64], Some(I32), &[vm, base, pcp]).unwrap();
            self.b.ins().jump(after, &[r.into()]);
            self.b.switch_to_block(after);
            status
        } else {
            self.call_fn(f, &[I64, I64, I64], Some(I32), &[vm, base, pcp]).unwrap()
        };
        let r = match native {
            Some((after, status)) => {
                self.b.ins().jump(after, &[r.into()]);
                self.b.switch_to_block(after);
                status
            }
            None => r,
        };
        // An exception: the callee's window is gone (the unwinder released it), so what the
        // frame holds above R[A] is the VM's.
        let before = self.reps.clone();
        for r in a + 1..nregs {
            self.reps[r] = Rep::Frame;
        }
        let threw = self.b.ins().icmp_imm_u(IntCC::Equal, r, vmj::CALL_THREW as i64);
        self.exit_if(threw, i.pc, true);
        self.reps = before;
        let left = self.b.ins().icmp_imm_u(IntCC::Equal, r, vmj::CALL_LEAVE as i64);
        self.exit_if(left, i.pc, false);
        if let Some(done) = done {
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(done);
        }
        for r in a..nregs {
            self.reps[r] = Rep::Frame;
        }
        if i.class == Class::New {
            self.reps[i.c()] = Rep::Frame;
        }
    }

    /// A call compiled code may make itself ("Calls", in the crate's docs): the callee's compiled
    /// code entered from here, on a frame above this function's registers, when the guard holds
    /// (`direct`); else the VM's call of the window the bytecode has (`vmj::call`). R[A] holds the
    /// result after either as the VM's call leaves it (in the frame), or a typed function's result
    /// as its type (`Ins::call_ret`).
    fn call_up(&mut self, i: &Ins, d: Direct) {
        let (a, n) = (i.a(), plan::call_args(i.w, self.p));
        let nregs = self.reps.len();
        let typed = i.call_ret;
        let (done, generic) = (self.b.create_block(), self.b.create_block());
        if let Some(t) = typed {
            self.b.append_block_param(done, if t == Ty::F64 { F64 } else { I32 });
        }
        let before = self.reps.clone();
        if let Some(t) = d.host
            && let Some(fast) = t.fast
            && a + 4 + n <= nregs
        {
            // A host function the module imports, read from its slot in this block (`plan::Direct`):
            // what R[A] holds once it holds an object, so one test and its fast entry.
            let f = self.bits(a);
            let obj = self.is_object(f);
            let obj = self.guard(obj);
            let hb = self.b.create_block();
            self.b.ins().brif(obj, hb, &[], generic, &[]);
            self.b.switch_to_block(hb);
            let r = self.host_fast(i, a, n, fast as usize, t.data, generic);
            // The result to R[A], whose count on the callee goes (an object: no test).
            let f = self.load_slot(a);
            self.b.ins().store(mem(), r, self.base, (8 * a) as i32);
            self.decref_inline(f);
            self.b.ins().jump(done, &[]);
        } else {
            // A host function's fast entry, called from here (`host_call`), at a site that enters
            // no callee directly; else the VM's call, on the window where the bytecode has it.
            let host = (typed.is_none() && i.op() != Op::CallT && a + 4 + n <= nregs).then(|| self.b.create_block());
            self.direct(i, d, generic, done, host);
            if let Some(hb) = host {
                self.reps = before.clone();
                self.b.switch_to_block(hb);
                self.host_call(i, a, n, done, generic);
            }
        }
        self.reps = before.clone();
        self.b.switch_to_block(generic);
        for r in a..(a + 4 + n).min(nregs) {
            self.spill(r);
        }
        self.count("call", i.pc);
        let (vm, base, pcp) = (self.vm, self.base, self.code_at(i.pc));
        let st = self.call_fn(vmj::call as *const () as usize, &[I64, I64, I64], Some(I32), &[vm, base, pcp]).unwrap();
        // An exception: the callee's window is gone (the unwinder released it), so what the
        // frame holds above R[A] is the VM's. Nothing done (the native stack is low): the
        // interpreter makes the call.
        for r in a + 1..nregs {
            self.reps[r] = Rep::Frame;
        }
        let threw = self.b.ins().icmp_imm_u(IntCC::Equal, st, vmj::CALL_THREW as i64);
        self.exit_if(threw, i.pc, true);
        self.reps = before;
        let left = self.b.ins().icmp_imm_u(IntCC::Equal, st, vmj::CALL_LEAVE as i64);
        self.exit_if(left, i.pc, false);
        match typed {
            Some(t) => {
                let v = self.load_slot(a);
                let x = if t == Ty::F64 { self.b.ins().bitcast(F64, MemFlagsData::new(), v) } else { self.b.ins().ireduce(I32, v) };
                self.b.ins().jump(done, &[x.into()]);
            }
            None => {
                self.b.ins().jump(done, &[]);
            }
        }
        self.b.switch_to_block(done);
        for r in a..nregs {
            self.reps[r] = Rep::Frame;
        }
        if let Some(t) = typed {
            let x = self.b.block_params(done)[0];
            self.set(a, if t == Ty::F64 { Rep::Float } else { Rep::Int }, x);
        }
    }

    /// A call of a host function by its fast entry (`host::FastCall`, "Calls of host functions" in
    /// the crate's docs), made here: when R[A] is a native whose `HostFn` has a fast entry, the
    /// entry is called with the B arguments as they are (it converts them itself, and calls the
    /// ordinary path for what it does not take; it makes the VM enterable itself, so this code
    /// does not touch the VM: one value fewer for the function's registers): the function may call
    /// back into JS, make values, throw. The result replaces the callee in R[A], whose count on it
    /// goes (R[A] holds one for the whole call), and on to `done`; an exception leaves with
    /// `JIT_THROW` at the call, R[A] still the callee's, as after the VM's call. Anything else goes
    /// on to `generic`, the VM's call, with nothing done; it makes the site `SITE_VM`, which the
    /// direct guard sends there at once from then on (every third pass in the fuel mode goes there
    /// too, and marks nothing). Only a `SITE_NEVER` site comes here (`direct`): one that has
    /// entered a callee directly keeps that entry.
    ///
    /// The arguments are lent, not moved: their bits are stored above this function's registers
    /// (as a direct call's frame is, with plain stores, once the slots hold nothing to release:
    /// `clear_above`), not in the window, which is dead after the call (nothing above R[A] is
    /// read before it is written) and so is not stored at all. A slot there that got a value which
    /// may be a heap value (a register the frame holds) is given undefined back after the call. Room for them on the register stack, and on
    /// the native stack, is the function's entry's test: a call in `Plan::direct` is made in a
    /// function that tests both for its direct calls.
    fn host_call(&mut self, i: &Ins, a: usize, n: usize, done: Block, generic: Block) {
        let nregs = self.reps.len();
        // Every way to the VM's call but the fuel's marks the site `SITE_VM` (`no_fast`).
        let no_fast = self.b.create_block();
        self.b.set_cold_block(no_fast);
        let next = |s: &mut Self, ok: ir::Value, to: Block| {
            let b = s.b.create_block();
            s.b.ins().brif(ok, b, &[], to, &[]);
            s.b.switch_to_block(b);
        };
        let f = self.bits(a);
        let obj = self.is_object(f);
        next(self, obj, no_fast);
        let p = self.ptr(f);
        let kind = self.b.ins().uload8(I32, mem(), p, layout::KIND);
        let native = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::NATIVE as i64);
        next(self, native, no_fast);
        let host = self.b.ins().load(I64, mem(), p, layout::NATIVE_HOST);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, host, 0);
        next(self, some, no_fast);
        let fast = self.b.ins().load(I64, mem(), host, layout::HOSTFN_FAST);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, fast, 0);
        next(self, some, no_fast);
        let forced = self.guard_forced();
        next(self, forced, generic);
        self.count("host function's fast entry", i.pc);
        if let Some(hook) = vmj::native_hook() {
            let vm = self.vm;
            self.call_fn(hook as usize, &[I64], None, &[vm]);
        }
        let data = self.b.ins().load(I64, mem(), host, layout::HOSTFN_DATA);
        // The arguments above the registers, lent. What reading them does to the representations
        // (a register loaded from the frame) is this branch's: the VM's call starts from before.
        let before = self.reps.clone();
        let argv = self.b.ins().iadd_imm_s(self.base, 8 * nregs as i64);
        let offs: Vec<i32> = (0..n).map(|j| (8 * j) as i32).collect();
        self.clear_above(argv, &offs, n, generic);
        let mut lent = Vec::new();
        for j in 0..n {
            let r = a + 4 + j;
            let heap = !matches!(self.reps[r], Rep::Int | Rep::Float | Rep::Boxed);
            let v = self.bits(r);
            self.b.ins().store(mem(), v, argv, (8 * j) as i32);
            if heap {
                lent.push(j);
            }
        }
        let argc = self.k64(n as u64);
        let mut sig = Signature::new(self.call_conv);
        sig.params.extend([AbiParam::new(I64), AbiParam::new(I64), AbiParam::new(I64)]);
        sig.returns.push(AbiParam::new(I64));
        let sig = self.b.import_signature(sig);
        let call = self.b.ins().call_indirect(sig, fast, &[data, argv, argc]);
        let r = self.b.inst_results(call)[0];
        // What the call needs after it is made again from the frame's base (R[A] still holds the
        // callee): fewer values live across it, more registers for the rest of the function.
        let argv = self.b.ins().iadd_imm_s(self.base, 8 * nregs as i64);
        for j in lent {
            self.store_undef(argv, (8 * j) as i32);
        }
        let f = self.load_slot(a);
        // An exception: what the frame holds above R[A] is the VM's, as after its call.
        let saved = self.reps.clone();
        for reg in a + 1..nregs {
            self.reps[reg] = Rep::Frame;
        }
        let threw = self.b.ins().icmp_imm_u(IntCC::Equal, r, Value::EXCEPTION.bits() as i64);
        self.exit_if(threw, i.pc, true);
        self.reps = saved;
        // The result to R[A], whose count on the callee goes (an object: no test).
        self.b.ins().store(mem(), r, self.base, (8 * a) as i32);
        self.decref_inline(f);
        self.b.ins().jump(done, &[]);
        self.reps = before;
        // Another callee: the site goes to the VM's call from now on (`SITE_VM`).
        self.b.switch_to_block(no_fast);
        let site = self.sites[&i.pc];
        let at = self.k64(site as u64);
        let vm_seen = self.k64(vmj::SITE_VM as u64);
        self.b.ins().store(mem(), vm_seen, at, core::mem::offset_of!(vmj::Site, seen) as i32);
        self.b.ins().jump(generic, &[]);
    }

    /// The call of a host function's fast entry (`fast`, with its `data`) known when this function
    /// is compiled, on the `n` arguments of the window at R[A] lent above this function's registers
    /// (as `host_call` lends them: `clear_above` first, which may go to `generic` with nothing
    /// done): the result's bits (owned). An exception leaves with `JIT_THROW` at the call, what
    /// the frame holds above R[A] the VM's. `stats` and `profile` builds call the VM's hook first.
    fn host_fast(&mut self, i: &Ins, a: usize, n: usize, fast: usize, data: usize, generic: Block) -> ir::Value {
        let nregs = self.reps.len();
        self.count("host import's fast entry", i.pc);
        if let Some(hook) = vmj::native_hook() {
            let vm = self.vm;
            self.call_fn(hook as usize, &[I64], None, &[vm]);
        }
        let argv = self.b.ins().iadd_imm_s(self.base, 8 * nregs as i64);
        let offs: Vec<i32> = (0..n).map(|j| (8 * j) as i32).collect();
        self.clear_above(argv, &offs, n, generic);
        let mut lent = Vec::new();
        for j in 0..n {
            let r = a + 4 + j;
            let heap = !matches!(self.reps[r], Rep::Int | Rep::Float | Rep::Boxed);
            let v = self.bits(r);
            self.b.ins().store(mem(), v, argv, (8 * j) as i32);
            if heap {
                lent.push(j);
            }
        }
        let (data, argc) = (self.k64(data as u64), self.k64(n as u64));
        let r = self.call_fn(fast, &[I64, I64, I64], Some(I64), &[data, argv, argc]).unwrap();
        let argv = self.b.ins().iadd_imm_s(self.base, 8 * nregs as i64);
        for j in lent {
            self.store_undef(argv, (8 * j) as i32);
        }
        let saved = self.reps.clone();
        for reg in a + 1..nregs {
            self.reps[reg] = Rep::Frame;
        }
        let threw = self.b.ins().icmp_imm_u(IntCC::Equal, r, Value::EXCEPTION.bits() as i64);
        self.exit_if(threw, i.pc, true);
        self.reps = saved;
        r
    }

    /// `CallI` (docs/host-imports.md, "Calls"): a host function the module imports, called with
    /// its arguments in their representations. The function its slot holds is known now
    /// (`vmj::import_target`): the slot holds it from the link on, or undefined once its context
    /// is freed, so the one test of the slot for an object is the guard, and its fast entry and
    /// data are constants (`host_fast`; a typed register's bits are the number the entry takes).
    /// The result is held as `rep` says (a double, an int32: a number of the other form is
    /// converted inline, anything else is `vmj::calli_result`'s TypeError; a value goes to the
    /// frame). Anything else (no function now, one with no fast entry, the fuel's every third
    /// pass) runs the instruction's handler, a step, with the arguments stored.
    fn call_import(&mut self, i: &Ins, n: usize, rep: u8) {
        let a = i.a();
        let nregs = self.reps.len();
        let (done, generic) = (self.b.create_block(), self.b.create_block());
        let ty = match rep {
            1 => Some(F64),
            2 => Some(I32),
            _ => None,
        };
        if let Some(t) = ty {
            self.b.append_block_param(done, t);
        }
        let before = self.reps.clone();
        let target = vmj::import_target(self.p, opcode::bx(i.w));
        // SAFETY: a host function's signature lives as long as the function, which the slot holds
        // whenever it holds an object.
        let raw = target.and_then(|t| (!t.signature.is_null()).then(|| unsafe { &*t.signature })).filter(|s| !s.raw.is_null() && !raw_off());
        let fast = target.and_then(|t| t.fast).filter(|_| a + 4 + n <= nregs);
        if let Some(tg) = target
            && (raw.is_some() || fast.is_some())
        {
            let at = self.k64(unsafe { self.slots.add(opcode::bx(i.w)) } as u64);
            let f = self.b.ins().load(I64, mem(), at, 0);
            let obj = self.is_object(f);
            let obj = self.guard(obj);
            let hb = self.b.create_block();
            self.b.ins().brif(obj, hb, &[], generic, &[]);
            self.b.switch_to_block(hb);
            // The raw entry, its numbers unboxed; else the fast entry on the boxed window.
            let unboxed = match raw {
                Some(sig) => self.raw_import(i, n, rep, sig, tg.data),
                None => None,
            };
            match (unboxed, ty) {
                (Some(x), Some(_)) => {
                    self.b.ins().jump(done, &[x.into()]);
                }
                (Some(v), None) => {
                    self.set_frame(a, v);
                    self.b.ins().jump(done, &[]);
                }
                (None, _) if fast.is_none() => {
                    self.b.ins().jump(generic, &[]);
                }
                (None, None) => {
                    let r = self.host_fast(i, a, n, fast.unwrap() as usize, tg.data, generic);
                    self.set_frame(a, r);
                    self.b.ins().jump(done, &[]);
                }
                (None, Some(t)) => {
                    let r = self.host_fast(i, a, n, fast.unwrap() as usize, tg.data, generic);
                    let x = self.typed_result(i, r, rep, t);
                    self.b.ins().jump(done, &[x.into()]);
                }
            }
        } else {
            self.b.ins().jump(generic, &[]);
        }
        // The handler, on the arguments stored: it writes R[A] (the callee, then the result in
        // its representation) and R[A + 3]; nothing above R[A] is read after it.
        self.reps = before;
        self.b.switch_to_block(generic);
        for r in a + 4..a + 4 + n {
            self.spill(r);
        }
        self.count("step", i.pc);
        let f = vmj::STEPS[Op::CallI as usize].expect("CallI's step") as usize;
        let pc = self.code_at(i.pc);
        let (base, vm) = (self.base, self.vm);
        let st = self.call_fn(f, &[I64, I64, I64], Some(I32), &[pc, base, vm]).unwrap();
        let saved = self.reps.clone();
        for r in a + 1..nregs {
            self.reps[r] = Rep::Frame;
        }
        let threw = self.b.ins().icmp_imm_u(IntCC::Equal, st, JIT_THROW as i64);
        self.exit_if(threw, i.pc, true);
        self.reps = saved;
        match ty {
            None => {
                self.b.ins().jump(done, &[]);
            }
            Some(t) => {
                let v = self.load_slot(a);
                let x = if t == F64 { self.b.ins().bitcast(F64, MemFlagsData::new(), v) } else { self.b.ins().ireduce(I32, v) };
                self.b.ins().jump(done, &[x.into()]);
            }
        }
        self.b.switch_to_block(done);
        for r in a..nregs {
            self.reps[r] = Rep::Frame;
        }
        match ty {
            Some(t) => {
                let x = self.b.block_params(done)[0];
                self.set(a, if t == F64 { Rep::Float } else { Rep::Int }, x);
            }
            None => self.reps[a] = Rep::Frame,
        }
    }

    /// The raw entry of the host function a `CallI` calls (`Signature::raw`, docs/host-imports.md,
    /// "The unboxed call"): `r raw(data, status, a1, ..., an)`, each argument in the machine
    /// register of its C type, made from its typed register as the host's own conversion makes it
    /// (a double cut to a single, an int32 to its width, a double to a 64-bit integer saturating,
    /// a value to its truthiness), the result taken back the same way. No window, no boxing, no
    /// fast entry. The VM is made enterable first (`Vm::native.top` past this frame's registers,
    /// as a native's call makes it), for every function: one that calls back into JS, makes a
    /// value or throws enters the VM, and so does a leaf's panic (made an error). Nothing else is
    /// synced: a heap value is never only in a machine register (the frame holds it), and what
    /// the callee runs cannot read this frame's typed registers. `status` (a stack slot, 0 before)
    /// says it threw (1) or panicked (2): either way the exception is pending, and compiled code
    /// leaves with `JIT_THROW` at the call, where the interpreter unwinds.
    fn raw_import(&mut self, i: &Ins, n: usize, rep: u8, sig: &tsundere_core::host::Signature, data: usize) -> Option<ir::Value> {
        use tsundere_core::host::TypeKind as K;
        let a = i.a();
        let nregs = self.reps.len();
        let params: Vec<_> = sig.params.iter().copied().filter(|t| t.kind != K::Context && t.flags & tsundere_core::host::TypeDesc::THIS == 0).collect();
        if params.len() != n {
            return None;
        }
        self.count("host import's raw entry", i.pc);
        if let Some(hook) = vmj::native_hook() {
            let vm = self.vm;
            self.call_fn(hook as usize, &[I64], None, &[vm]);
        }
        // The VM ready for the function as for any native's call: past this frame's registers. A
        // leaf that cannot throw needs it too: its panic is made an error, which enters the VM.
        let top = self.b.ins().iadd_imm_s(self.base, 8 * nregs as i64);
        let vm = self.vm;
        self.b.ins().store(mem(), top, vm, layout::VM_NATIVE_TOP);
        let status = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 4, 2));
        let zero = self.k32(0);
        self.b.ins().stack_store(I64, zero, status, 0);
        let status_at = self.b.ins().stack_addr(I64, status, 0);
        let mut csig = Signature::new(self.call_conv);
        csig.params.push(AbiParam::new(I64));
        csig.params.push(AbiParam::new(I64));
        let mut args = vec![self.k64(data as u64), status_at];
        for (j, t) in params.iter().enumerate() {
            let r = a + 4 + j;
            let (param, v) = match t.kind {
                K::F64 => (AbiParam::new(F64), self.f(r)),
                K::F32 => {
                    let x = self.f(r);
                    (AbiParam::new(F32), self.b.ins().fdemote(F32, x))
                }
                K::I64 => {
                    let x = self.f(r);
                    (AbiParam::new(I64), self.b.ins().fcvt_to_sint_sat(I64, x))
                }
                K::U64 => {
                    let x = self.f(r);
                    (AbiParam::new(I64), self.b.ins().fcvt_to_uint_sat(I64, x))
                }
                K::I32 | K::U32 => (AbiParam::new(I32), self.w(r)),
                K::I16 => {
                    let x = self.w(r);
                    (AbiParam::new(I16).sext(), self.b.ins().ireduce(I16, x))
                }
                K::U16 => {
                    let x = self.w(r);
                    (AbiParam::new(I16).uext(), self.b.ins().ireduce(I16, x))
                }
                K::I8 => {
                    let x = self.w(r);
                    (AbiParam::new(I8).sext(), self.b.ins().ireduce(I8, x))
                }
                K::U8 => {
                    let x = self.w(r);
                    (AbiParam::new(I8).uext(), self.b.ins().ireduce(I8, x))
                }
                K::Bool => (AbiParam::new(I8).uext(), self.truthy(r)),
                _ => return None,
            };
            csig.params.push(param);
            args.push(v);
        }
        let ret = match sig.result.kind {
            K::F64 => Some(AbiParam::new(F64)),
            K::F32 => Some(AbiParam::new(F32)),
            K::I32 | K::U32 => Some(AbiParam::new(I32)),
            K::I16 => Some(AbiParam::new(I16).sext()),
            K::U16 => Some(AbiParam::new(I16).uext()),
            K::I8 => Some(AbiParam::new(I8).sext()),
            K::U8 | K::Bool => Some(AbiParam::new(I8).uext()),
            K::I64 | K::U64 => Some(AbiParam::new(I64)),
            K::Undefined => None,
            _ => return None,
        };
        csig.returns.extend(ret);
        let sref = self.b.import_signature(csig);
        let callee = self.k64(sig.raw as u64);
        let call = self.b.ins().call_indirect(sref, callee, &args);
        let r = self.b.inst_results(call).first().copied();
        let st = self.b.ins().stack_load(I64, I32, status, 0);
        let threw = self.b.ins().icmp_imm_u(IntCC::NotEqual, st, 0);
        let saved = self.reps.clone();
        for reg in a + 1..nregs {
            self.reps[reg] = Rep::Frame;
        }
        self.exit_if(threw, i.pc, true);
        self.reps = saved;
        // The result as the number it is (a double, or an int32 for the narrower integers), as
        // `finish` would make the value; a NaN made the one pattern (`Value::number`).
        let num = match (sig.result.kind, r) {
            (K::F64, Some(x)) => Some(self.canonical(x)),
            (K::F32, Some(x)) => {
                let d = self.b.ins().fpromote(F64, x);
                Some(self.canonical(d))
            }
            (K::U32, Some(x)) => Some(self.b.ins().fcvt_from_uint(F64, x)),
            (K::I64, Some(x)) => Some(self.b.ins().fcvt_from_sint(F64, x)),
            (K::U64, Some(x)) => Some(self.b.ins().fcvt_from_uint(F64, x)),
            (K::I32, Some(x)) => Some(x),
            (K::I16 | K::I8, Some(x)) => Some(self.b.ins().sextend(I32, x)),
            (K::U16 | K::U8, Some(x)) => Some(self.b.ins().uextend(I32, x)),
            _ => None,
        };
        // In the representation the mode says: a double, an int32, or a value (the bits of the
        // number, a boolean, undefined: a result the program drops, or one of no number).
        Some(match (rep, num) {
            (1 | 2, Some(x)) => x,
            (_, Some(x)) if self.b.func.dfg.value_type(x) == F64 => self.b.ins().bitcast(I64, MemFlagsData::new(), x),
            (_, Some(x)) => self.box_int(x),
            (_, None) if sig.result.kind == K::Bool => {
                let x = r.expect("a boolean result");
                let (t, f) = (self.k64(Value::TRUE.bits()), self.k64(Value::FALSE.bits()));
                let on = self.b.ins().icmp_imm_u(IntCC::NotEqual, x, 0);
                self.b.ins().select(on, t, f)
            }
            (_, None) => self.k64(Value::UNDEFINED.bits()),
        })
    }

    /// A `CallI` result's bits `r` (owned) as its representation (`rep` 1: a double, 2: an int32;
    /// `t` the type of either): a number of that form as it is, an int32 made a double, anything
    /// else through `vmj::calli_result` (an int32 a C host gave as a double; else the TypeError,
    /// which leaves).
    fn typed_result(&mut self, i: &Ins, r: ir::Value, rep: u8, t: ir::Type) -> ir::Value {
        let (fast, slow, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        self.b.append_block_param(done, t);
        if t == F64 {
            let dbl = self.is_double(r);
            let (d, other) = (self.b.create_block(), self.b.create_block());
            self.b.ins().brif(dbl, d, &[], other, &[]);
            self.b.switch_to_block(d);
            let x = self.b.ins().bitcast(F64, MemFlagsData::new(), r);
            self.b.ins().jump(done, &[x.into()]);
            self.b.switch_to_block(other);
            let int = self.is_int(r);
            self.b.ins().brif(int, fast, &[], slow, &[]);
            self.b.switch_to_block(fast);
            let w = self.b.ins().ireduce(I32, r);
            let x = self.b.ins().fcvt_from_sint(F64, w);
            self.b.ins().jump(done, &[x.into()]);
        } else {
            let int = self.is_int(r);
            self.b.ins().brif(int, fast, &[], slow, &[]);
            self.b.switch_to_block(fast);
            let x = self.b.ins().ireduce(I32, r);
            self.b.ins().jump(done, &[x.into()]);
        }
        self.b.switch_to_block(slow);
        let (vm, k) = (self.vm, self.k32(rep as i64));
        let v = self.call_fn(vmj::calli_result as *const () as usize, &[I64, I64, I32], Some(I64), &[vm, r, k]).unwrap();
        let saved = self.reps.clone();
        for reg in i.a() + 1..self.reps.len() {
            self.reps[reg] = Rep::Frame;
        }
        self.throw_if_exception(v, i.pc);
        self.reps = saved;
        let x = if t == F64 { self.b.ins().bitcast(F64, MemFlagsData::new(), v) } else { self.b.ins().ireduce(I32, v) };
        self.b.ins().jump(done, &[x.into()]);
        self.b.switch_to_block(done);
        self.b.block_params(done)[0]
    }

    /// A direct call ("Calls", in the crate's docs): the callee's compiled code entered from here,
    /// on a frame built above this function's registers, and its return taken from there; on to
    /// `done` with the call made as the VM's call leaves it (R[A] the result in the frame, or a
    /// typed function's result as `done`'s parameter), or to `generic` before anything was done.
    ///
    /// The guard: R[A] holds the typed function `Direct::callee` whose code is known here (a
    /// closure of it, which its slot proves once it holds an object), or a closure whose compiled
    /// code is the one the site entered last (`Site::seen`, which the VM fills:
    /// `vmj::direct_entry`): that entry stands for a function that takes exactly the call's
    /// arguments and makes its returns itself, and is the address of code that is never freed, so
    /// no other function's closure can have it. Then room for the frame on the native stack (as
    /// `vmj::call`) and on the register stack for a frame of any size (near its end the VM's call
    /// decides where the stack-overflow RangeError comes, as without compiled code). In the fuel
    /// mode every third pass takes the VM's call.
    ///
    /// The frame is built above this function's registers with plain stores, once the slots it
    /// writes hold nothing to release (`clear_above`: a dead register of an interpreted frame
    /// further out may lie there, which the frame rules allow): the callee without a count of its
    /// own (R[A] holds one throughout the call, or the typed function's slot, and nothing the
    /// callee runs can write this frame's registers), `this` and the arguments moved there (a
    /// value the frame held leaves an undefined behind it: the callee releases its parameters, as
    /// it would in the window), the links not written: nothing reads them while the callee's
    /// compiled code runs (an unwinding stops at the frames it calls through the VM, whose links
    /// it writes), and when it leaves to the VM the frame becomes one the interpreter runs
    /// (`vmj::finish_up`). The callee's return leaves the result in its callee slot, which moves
    /// to R[A]; the slot is left undefined.
    fn direct(&mut self, i: &Ins, d: Direct, generic: Block, done: Block, host: Option<Block>) {
        let (a, n) = (i.a(), plan::call_args(i.w, self.p));
        let nregs = self.reps.len();
        let callt = i.op() == Op::CallT;
        let site = self.sites[&i.pc];
        // `CallT`'s callee is its slot's, which holds it throughout (its function's closure from
        // before any code runs to the end of its context): R[A] is not written.
        let f = if callt {
            let at = self.k64(unsafe { self.slots.add(opcode::bx(i.w)) } as u64);
            self.b.ins().load(I64, mem(), at, 0)
        } else {
            self.bits(a)
        };
        let next = |s: &mut Self, ok: ir::Value| {
            let b = s.b.create_block();
            s.b.ins().brif(ok, b, &[], generic, &[]);
            s.b.switch_to_block(b);
        };
        let entry = match d.callee.and_then(|q| static_entry(self.p, q)) {
            Some(e) => {
                let obj = self.is_object(f);
                let obj = self.guard(obj);
                next(self, obj);
                Err(e)
            }
            None => {
                // A site that will never enter its callee directly goes on at once; one whose
                // callee is not the one it entered last tells the VM (`vmj::fill_site`), which
                // records it when it can be entered, or that the site never will.
                let at = self.k64(site as u64);
                let seen = self.b.ins().load(I64, mem(), at, core::mem::offset_of!(vmj::Site, seen) as i32);
                // `SITE_NEVER` or `SITE_VM`, the two below `SITE_OFF`. A `SITE_NEVER` site may
                // call a host function's fast entry (`host`); a `SITE_VM` one does not.
                let never = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, seen, vmj::SITE_OFF as i64);
                let (fill, go) = (self.b.create_block(), self.b.create_block());
                self.b.set_cold_block(fill);
                match host {
                    Some(hb) => {
                        let off = self.b.create_block();
                        self.b.ins().brif(never, off, &[], go, &[]);
                        self.b.switch_to_block(off);
                        let vm = self.b.ins().icmp_imm_u(IntCC::Equal, seen, vmj::SITE_VM as i64);
                        self.b.ins().brif(vm, generic, &[], hb, &[]);
                    }
                    None => {
                        self.b.ins().brif(never, generic, &[], go, &[]);
                    }
                }
                self.b.switch_to_block(go);
                let to_fill = |s: &mut Self, ok: ir::Value| {
                    let b = s.b.create_block();
                    s.b.ins().brif(ok, b, &[], fill, &[]);
                    s.b.switch_to_block(b);
                };
                let obj = self.is_object(f);
                to_fill(self, obj);
                let fp = self.ptr(f);
                let kind = self.b.ins().uload8(I32, mem(), fp, layout::KIND);
                let closure = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::CLOSURE as i64);
                to_fill(self, closure);
                let entry = self.b.ins().load(I64, mem(), fp, layout::CLOSURE_DIRECT);
                let same = self.b.ins().icmp(IntCC::Equal, entry, seen);
                // A polymorphic site (`SITE_POLY`) tests the callee as `vmj::direct_entry` does:
                // compiled code, the call's arguments as its parameters, no generator or async
                // function; what fails goes to the VM's call.
                let (polyb, hit) = (self.b.create_block(), self.b.create_block());
                self.b.ins().brif(same, hit, &[], polyb, &[]);
                self.b.switch_to_block(polyb);
                let poly = self.b.ins().icmp_imm_u(IntCC::Equal, seen, vmj::SITE_POLY as i64);
                to_fill(self, poly);
                let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, entry, 0);
                next(self, some);
                // A closure of a function the JIT has not compiled yet (`vmj::lazy_entry`), whose
                // `JIT_LEAVE` would make this caller leave its compiled code: the VM's call.
                let lazy = self.k64(vmj::lazy_entry_at() as u64);
                let compiled = self.b.ins().icmp(IntCC::NotEqual, entry, lazy);
                next(self, compiled);
                let nparams = self.b.ins().uload8(I32, mem(), fp, layout::HDR_A);
                let given = self.b.ins().icmp_imm_u(IntCC::Equal, nparams, n as i64);
                next(self, given);
                let proto = self.b.ins().load(I64, mem(), fp, layout::CLOSURE_PROTO);
                let flags = self.b.ins().uload8(I32, mem(), proto, layout::PROTO_FLAGS);
                let odd = self.b.ins().band_imm_u(flags, (vmj::flags::GENERATOR | vmj::flags::ASYNC) as i64);
                let plain = self.b.ins().icmp_imm_u(IntCC::Equal, odd, 0);
                next(self, plain);
                self.b.ins().jump(hit, &[]);
                self.b.switch_to_block(hit);
                let forced = self.guard_forced();
                next(self, forced);
                let cont = self.b.current_block().unwrap();
                self.b.switch_to_block(fill);
                self.call_fn(vmj::fill_site as *const () as usize, &[I64, I64], None, &[at, f]);
                self.b.ins().jump(generic, &[]);
                self.b.switch_to_block(cont);
                Ok(entry)
            }
        };
        // The slots the frame takes must hold nothing to release (`clear_above`).
        let up = self.b.ins().iadd_imm_s(self.base, 8 * nregs as i64);
        let writes_this = i.op() == Op::CallM || d.callee.is_none_or(|q| plan::reads_this(unsafe { &*q }));
        let offs: Vec<i32> = core::iter::once(0).chain(writes_this.then_some(24)).chain((0..n).map(|j| 32 + 8 * j as i32)).collect();
        self.clear_above(up, &offs, 4 + n, generic);
        if let Some(counters) = vmj::profile_counters() {
            for c in counters {
                let at = self.k64(c as u64);
                let v = self.b.ins().load(I64, mem(), at, 0);
                let v = self.b.ins().iadd_imm_s(v, 1);
                self.b.ins().store(mem(), v, at, 0);
            }
        }
        // The frame: the callee, `this`, the arguments.
        self.b.ins().store(mem(), f, up, 0);
        // A typed function's parameter of a number type holds a number: nothing to move.
        // SAFETY: a function of the module.
        let number = |j: usize| d.callee.is_some_and(|q| unsafe { (*q).sig.as_ref() }.is_some_and(|s| s.params.get(j).is_some_and(|t| *t != Ty::Dyn)));
        let mut moves = Vec::new();
        if i.op() == Op::CallM {
            moves.push((a + 3, 24, false));
        } else if d.callee.is_none_or(|q| plan::reads_this(unsafe { &*q })) {
            // `this` of a call; a function that never reads it finds a value that needs no
            // release there, which its return releases as such.
            self.store_undef(up, 24);
        }
        moves.extend((0..n).map(|j| (a + 4 + j, 32 + 8 * j as i32, number(j))));
        let reps_before = self.reps.clone();
        let mut moved = Vec::new();
        for (r, off, number) in moves {
            let held = self.reps[r].in_frame();
            let v = self.bits(r);
            self.b.ins().store(mem(), v, up, off);
            if held && !number {
                let base = self.base;
                self.store_undef(base, (8 * r) as i32);
                moved.push((r, off, v));
            }
        }
        let nb = self.b.ins().iadd_imm_s(up, 24);
        let vm = self.vm;
        let status = match entry {
            Err(StaticEntry::Itself) => {
                let call = self.b.ins().call(self.self_ref.expect("a function's own code"), &[nb, vm]);
                self.b.inst_results(call)[0]
            }
            Err(StaticEntry::At(e)) => self.call_fn(e, &[I64, I64], Some(I32), &[nb, vm]).unwrap(),
            Ok(entry) => {
                let mut sig = Signature::new(self.call_conv);
                sig.params.extend([AbiParam::new(I64), AbiParam::new(I64)]);
                sig.returns.push(AbiParam::new(I32));
                let sig = self.b.import_signature(sig);
                let call = self.b.ins().call_indirect(sig, entry, &[nb, vm]);
                self.b.inst_results(call)[0]
            }
        };
        // It made its return (`JIT_DONE`), or the VM finishes the call (`vmj::finish_up`), or it
        // did nothing (`JIT_LEAVE`: too little stack for its own direct calls): the window goes
        // back where the bytecode has it and the interpreter makes the call.
        let (got, slow, threw, notdone, leave) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        for b in [slow, threw, notdone, leave] {
            self.b.set_cold_block(b);
        }
        let left = self.b.ins().icmp_imm_u(IntCC::Equal, status, tsundere_core::object::JIT_LEAVE as i64);
        let checked = self.b.create_block();
        self.b.ins().brif(left, leave, &[], checked, &[]);
        self.b.switch_to_block(checked);
        let returned = self.b.ins().band_imm_u(status, JIT_DONE as i64);
        self.b.ins().brif(returned, got, &[], notdone, &[]);
        self.b.switch_to_block(leave);
        for &(r, off, v) in &moved {
            self.b.ins().store(mem(), v, self.base, (8 * r) as i32);
            self.store_undef(up, off);
        }
        self.store_undef(up, 0);
        let saved = core::mem::replace(&mut self.reps, reps_before);
        self.exit(i.pc, false);
        self.reps = saved;
        self.b.switch_to_block(notdone);
        self.b.ins().jump(slow, &[]);
        self.b.switch_to_block(slow);
        self.count("direct call finished by the VM", i.pc);
        let base = self.base;
        let st = self.call_fn(vmj::finish_up as *const () as usize, &[I64, I64, I64, I32], Some(I32), &[vm, base, up, status]).unwrap();
        let raised = self.b.ins().icmp_imm_u(IntCC::Equal, st, vmj::CALL_THREW as i64);
        self.b.ins().brif(raised, threw, &[], got, &[]);
        // An exception: the frame above is gone (the unwinder released it, the slot's count
        // included); R[A] gives back its count on the callee, as the window's slot would have, and
        // what this frame holds above R[A] is dead.
        self.b.switch_to_block(threw);
        let saved = self.reps.clone();
        if !callt {
            let base = self.base;
            self.store_undef(base, (8 * a) as i32);
            self.decref_inline(f);
        }
        for r in a..nregs {
            self.reps[r] = Rep::Frame;
        }
        self.exit(i.pc, true);
        self.reps = saved;
        // The result, in the callee slot: to R[A], whose count on the callee goes.
        self.b.switch_to_block(got);
        let v = self.b.ins().load(I64, mem(), up, 0);
        match i.call_ret {
            Some(t) => {
                // A number: nothing to move, and R[A] keeps what it held (its module slot holds the callee).
                let x = if t == Ty::F64 { self.b.ins().bitcast(F64, MemFlagsData::new(), v) } else { self.b.ins().ireduce(I32, v) };
                self.b.ins().jump(done, &[x.into()]);
            }
            None if callt => {
                self.store_undef(up, 0);
                self.set_frame(a, v);
                self.b.ins().jump(done, &[]);
            }
            None => {
                self.store_undef(up, 0);
                self.b.ins().store(mem(), v, self.base, (8 * a) as i32);
                self.decref_inline(f);
                self.b.ins().jump(done, &[]);
            }
        }
    }

    /// Any other instruction: through its handler, then on to where the handler went.
    fn step(&mut self, i: &Ins, edges: &Edges) {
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
