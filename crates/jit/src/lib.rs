//! tsundere-jit: compiles functions with typed code to machine code with Cranelift
//! (docs/jit.md). `tsundere-vm`'s `run`, `tsundere-capi`'s `tsun_new` and `tsun-dev` install
//! [`compile`] as `tsundere_core::vm::JIT_COMPILE` (their `dere` feature).
//!
//! Internal to `tsundere-vm`, the tsundere engine's library: published only because it needs
//! this crate. No stability: anything here may change in any release. Use `tsundere-vm`.
//!
//! # The protocol
//!
//! A compiled function stays a closure; its code is the closure's `entry` (`JitEntry` in the
//! VM's object.rs is the contract). The call opcode builds the frame exactly as for an
//! interpreted call and calls the entry, which returns the index of the instruction at which the
//! interpreter continues that frame, or that index with `JIT_THROW`: the instruction raised, the
//! exception is pending, and the interpreter unwinds from there. So compiled code is a
//! fast-forward of the interpreter from pc 0. It runs every instruction of the function (plan
//! has what each class is; `tsundere_core::interp::jit` the VM's side: steps, the property and
//! call paths), and leaves:
//!
//! - at a `Ret` / `RetUndef`, having made the return itself (`JIT_DONE`): the result written over
//!   the callee in its slot (the slot's count on the callee is the caller's to give back), the
//!   registers it may have left a heap value in released (`Plan::heap`), the rest of the window
//!   its caller's (`calls::release_window`); a function with a rest parameter, a generator or an
//!   async function stores the result and leaves the return to `op_ret`;
//! - before anything, when it calls its callees' compiled code itself and the stack has no room for
//!   that (`JIT_LEAVE`): the interpreter runs the frame;
//! - with an exception an instruction raised (`JIT_THROW`), in a step, a slow path or a callee;
//! - before an instruction no step may run (a generator's, `Throw`, a spread call), at a proved loop
//!   step that overflows (the interpreter reports it), and at a call or an accessor when the native
//!   stack is low (the interpreter makes it without a native frame).
//!
//! What may be a heap value is written to the frame at once with its count; compiled code holds
//! nothing else but numbers and primitives (plan, "Representations"; codegen, "The frame").
//!
//! A call whose callee is a closure with compiled code it can enter enters it from compiled code,
//! on a frame built above the caller's registers (codegen, `call_up`; docs/jit.md, "Calls");
//! every other callee is called through the VM.
//!
//! What is compiled: a function whose code reachable from pc 0 is at least a tenth typed
//! instructions (plan, `analyze`), at a call (`wait`: its first when it has a loop, else its
//! second), never when its closure is made. Under the typed opcodes' contract an operand of a `..F` /
//! `..W` opcode IS a double / an int32, so no tag is tested.
//!
//! A function the JIT cannot compile stays in the interpreter: the plan refuses it, or Cranelift
//! reports an error (it cannot be set up on this host, it rejects the IR, it cannot make the
//! memory executable); the JIT is optional, so none of these ends the program.
//!
//! Environment: `TSUN_DERE_LOG=1` prints what was compiled (where it can leave, what it runs
//! through the VM's handlers) or refused, and the compile time; `TSUN_DERE_CLIF=1` also prints the
//! optimised IR and the machine code; `TSUN_DERE_ALL=1` compiles every function, typed or not (the
//! `jit-all` executors of the test net); `TSUN_DERE_COUNT=1` counts, at each site, how often
//! compiled code asks the VM to run an instruction (a step, a call, a property's slow path) or
//! leaves, and prints the busiest sites when the process ends; `TSUN_DERE_SKIP=a,b` leaves the
//! functions of those names interpreted (to price one function's code); `TSUN_DERE_COLD=0` compiles
//! the misses of the guards on declared typed fields too (plan, `cold`); `TSUN_DERE_PERFMAP=1` names
//! each compiled function's code in `perf-<pid>.map` in the temporary directory (Linux `perf`
//! names samples in compiled code from it); `TSUN_DERE_FUEL=n` is a
//! test mode: compiled code counts the boundaries between the instructions it executes,
//! process-wide, and every `n`th one leaves to the interpreter, and every third guard it passes
//! takes its slow path (generated only when the variable is set).

mod codegen;
mod inline;
mod mem;
mod plan;

use cranelift_codegen::Context;
use cranelift_codegen::ir::types::{I32, I64};
use cranelift_codegen::ir::{AbiParam, UserFuncName};
use cranelift_frontend::FunctionBuilderContext;
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{Module, default_libcall_names};
use tsundere_core::object::JitEntry;
use tsundere_core::vm::Proto;
use tsundere_core::{Value, interp, number};
use std::cell::RefCell;
use std::time::Instant;

/// Installed as `JIT_COMPILE`: the compiled entry of `p`, or `None` to keep it interpreted.
///
/// # Safety
///
/// `p` is a live proto of the running module; the VM asks once per proto.
pub unsafe fn compile(p: *mut Proto) -> Option<JitEntry> {
    unsafe { compile_in(p, true) }.entry
}

// ---------------------------------------------------------------------------------------------
// Guesses that fail (docs/jit.md, "Guesses and exits")

/// The times a function is compiled again for one guess at a time (after that, once more with no
/// guess at all).
const RECOMPILES: u32 = 8;

/// The times compiled code of `p` may leave at one guess before the function is compiled again
/// without it: what compiling it again costs, in exits. A compile takes about 100 us for each of
/// the function's instructions, and an exit loses a few ns for each (the rest of the call runs
/// interpreted), so a guess is given up only after tens of exits for every word of the function:
/// one that fails on every pass of a loop within milliseconds, one that fails once a frame in a
/// long function not within an hour, where compiling it again (a quarter of a second) would
/// cost more than every exit it saves. `TSUN_DERE_LEFT=n`: after `n` exits, whatever the size
/// (a test's: 2 compiles again at once).
pub(crate) fn left_limit(p: &Proto) -> u32 {
    left_n().unwrap_or(256 + 32 * p.code.len() as u32)
}

/// `TSUN_DERE_LEFT=n`, read once.
pub(crate) fn left_n() -> Option<u32> {
    static N: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("TSUN_DERE_LEFT").ok().and_then(|v| v.parse::<u32>().ok()).filter(|n| *n > 0))
}

/// What the JIT keeps of a function it compiled: where its code leaves when a guess fails (the
/// instructions' indices, sorted) and how often each did; the guesses given up for good (the
/// instructions compiled with their whole slow path from now on: `plan::generic`); the word each
/// version of its code reads at its entry (the newest version's entry, 0 in the newest itself).
#[derive(Default)]
struct Watch {
    spec: Vec<u32>,
    with: Vec<Vec<u32>>,
    hits: Vec<u32>,
    generic: std::collections::HashSet<usize>,
    cells: Vec<*mut usize>,
    recompiles: u32,
    /// Code made at the function's first call: what it was compiled from (`tier`).
    first: Option<First>,
    /// The guesses inside its code's inlined bodies (`codegen::INLINE_PC` and an index here: a
    /// site's path and a pc of the callee; each version's code adds its own, so an index means
    /// the same in every version), and those given up, for good.
    vpcs: Vec<(Vec<u32>, u32)>,
    generic_inline: std::collections::HashSet<(Vec<u32>, usize)>,
    /// Its code's inlined sites (a path, the functions of its bodies; each version's added), by
    /// the index a site's miss counter reports (`inline_missed`).
    sites: Vec<(Vec<u32>, Vec<usize>)>,
    /// The word the newest code counts its entries down in before it asks `retier`, and the count
    /// it is set to when `retier` finds nothing to inline yet (four times the last, up to
    /// `RETIER_MOST`); how often `retier` compiled the function again (`RECOMPILES` at most).
    countdown: Option<*mut usize>,
    wait: usize,
    retiers: u32,
    /// The sites the newest code inlines, by pc (its own: a body's are not looked at).
    inlined_now: Vec<usize>,
    /// The sites of the newest code and its bodies that may yet be found to call a builtin
    /// compiled code reads itself (`Plan::quick_open`), each its function and pc.
    quick_open: Vec<(usize, usize)>,
}

/// What code made at a function's first call was compiled from, which `tier` compares with what
/// is there at its `calls`th entry (`unchanged`): the bytecode (the forms of its sites, their
/// caches' slots and shapes, the marks of misses) and the typed functions its direct calls call
/// that had no code yet (a call of one tests its callee, where one with code is entered at a
/// constant address: codegen, `static_entry`). With them the word its entries are counted down in,
/// and the count it is set to when the function is not compiled again.
struct First {
    code: Vec<u32>,
    callees: Vec<*mut Proto>,
    count: *mut usize,
    wait: usize,
    /// A site of it may have its callees compiled in later (`Plan::inline_pending`), and the
    /// code was not asked yet: its first count is made once more as it was, not doubled (the
    /// site's record starts with this code, so the first count ends before it says anything).
    pending: bool,
}

thread_local! {
    static WATCH: RefCell<std::collections::HashMap<usize, Watch>> = RefCell::new(std::collections::HashMap::new());
}

/// Installed as `JIT_FORGET` (`inline::forget`): functions are about to be freed. With every
/// function (the VM dropped) what the JIT kept of each by its address goes too.
///
/// # Safety
///
/// As `inline::forget`.
pub unsafe fn forget(range: Option<core::ops::Range<usize>>) -> bool {
    if range.is_none() {
        WATCH.with(|w| w.borrow_mut().clear());
    }
    unsafe { inline::forget(range) }
}

/// Installed as `JIT_LEFT`: compiled code of `p` left before the instruction `pc`. Where that is
/// a guess (a proof of a value's declared fields, a cached form, an operand's kind), it is
/// counted; at `left_limit` the instruction is compiled generic from now on and the function
/// compiled again: the code it had goes on to the new code at its entry (the closures and call
/// sites that hold it need nothing), and new closures get the new code.
///
/// # Safety
///
/// `p` is a live proto of a loaded module.
pub unsafe fn left(p: *mut Proto, pc: u32) {
    let again = WATCH.with(|w| {
        let mut w = w.borrow_mut();
        let Some(rec) = w.get_mut(&(p as usize)) else { return false };
        let Ok(k) = rec.spec.binary_search(&pc) else { return false };
        // Compiled once more with no guess at all: never again (a site counted as one that had
        // not run, `vmj::get_prop_unrun`, is still in `spec`).
        if rec.generic.contains(&usize::MAX) {
            return false;
        }
        rec.hits[k] = rec.hits[k].saturating_add(1);
        if rec.hits[k] < left_limit(unsafe { &*p }) {
            return false;
        }
        // A guess inside an inlined body is given up in that body (`plan::Known::generic`).
        for q in core::iter::once(pc).chain(rec.with[k].clone()) {
            if q & codegen::INLINE_PC == 0 {
                rec.generic.insert(q as usize);
            } else if let Some((path, x)) = rec.vpcs.get((q & !codegen::INLINE_PC) as usize).cloned() {
                rec.generic_inline.insert((path, x as usize));
            }
        }
        rec.recompiles += 1;
        if rec.recompiles > RECOMPILES {
            // Too many of its guesses fail: compiled once more with none (`plan::generic`), which
            // leaves nowhere on a guess.
            rec.generic.insert(usize::MAX);
        }
        true
    });
    if again {
        if env("TSUN_DERE_LOG") && pc & codegen::INLINE_PC != 0 {
            let at = WATCH.with(|w| w.borrow().get(&(p as usize)).and_then(|r| r.vpcs.get((pc & !codegen::INLINE_PC) as usize).cloned()));
            let (path, x) = at.unwrap_or_default();
            eprintln!("tsundere-jit: {} left too often in its body inlined at {path:?}, before the callee's pc {x}: compiled again", unsafe { &(*p).name });
        } else if env("TSUN_DERE_LOG") {
            let op = unsafe { (&(*p).code).get(pc as usize) }.and_then(|w| tsundere_core::opcode::decode(*w & 0xff));
            eprintln!("tsundere-jit: {} left too often before pc {pc} ({op:?}, declared {:?}): compiled again", unsafe { &(*p).name }, unsafe { (*p).hint(pc as usize) });
        }
        if let Some(entry) = unsafe { compile_again(p) } {
            unsafe { interp::jit::replace_compiled(p, entry) };
        }
    }
}

/// What the code of `p` calls where an inlined body of it left at a guess (codegen, `inline.rs`):
/// the code does not leave itself, so it tells `left` (the guess's index, `codegen::INLINE_PC`).
///
/// # Safety
///
/// As `left`.
pub(crate) unsafe extern "C" fn inline_left(p: *mut Proto, at: u32) {
    unsafe { left(p, at) }
}

/// What the code of `p` calls when the test of an inlined site (`id`, an index of `Watch::sites`)
/// missed as often as compiling the function again is worth (`left_limit`): the site met closures
/// of functions it had not seen when it was compiled (one it saw and did not inline is no miss).
/// The function is compiled again (one of its eight), its site with the bodies of what it saw by
/// then: each time one more function at least, until the site has seen more than `inline::WIDTH`
/// and is the call as written for good.
///
/// # Safety
///
/// As `left`.
pub(crate) unsafe extern "C" fn inline_missed(p: *mut Proto, id: u32) {
    let again = WATCH.with(|w| {
        let mut w = w.borrow_mut();
        let Some(rec) = w.get_mut(&(p as usize)) else { return false };
        if rec.generic.contains(&usize::MAX) {
            return false;
        }
        if rec.sites.get(id as usize).is_none() {
            return false;
        }
        rec.recompiles += 1;
        if rec.recompiles > RECOMPILES {
            rec.generic.insert(usize::MAX);
        }
        true
    });
    if again {
        if env("TSUN_DERE_LOG") {
            eprintln!("tsundere-jit: {}: an inlined call's test missed too often: compiled again", unsafe { &(*p).name });
        }
        if let Some(entry) = unsafe { compile_again(p) } {
            unsafe { interp::jit::replace_compiled(p, entry) };
        }
    }
}

/// Installed as `JIT_COMPILE_CALLEE`: the compiled entry of `p`, a function `compile` left
/// interpreted that compiled code calls, when it is small (`plan::SMALL_CALLEE`): compiled whatever
/// its instructions are, for its callers to enter directly.
///
/// # Safety
///
/// As `compile`.
pub unsafe fn compile_callee(p: *mut Proto) -> Option<JitEntry> {
    if !plan::small_callee(unsafe { &*p }) {
        return None;
    }
    let before = plan::FORCED.replace(p);
    let entry = unsafe { compile_in(p, true) }.entry;
    plan::FORCED.set(before);
    entry
}

/// The calls from compiled code after which a function the JIT left interpreted is compiled for
/// those callers (`tsundere_core::vm::JIT_CALLEE_CALLS`, `compile_callee`). Compiled, a small
/// untyped callee saves its compiled callers about 5 ns a call (a getter called from a typed loop:
/// 16.2 ns through the VM, 11.3 entered directly) and costs 0.2 to 0.6 ms to compile: it pays
/// after some 50 000 calls. Counted up to a fifth of that, a callee that turns out hot loses at
/// most a fifth of its compile to the nested runs before it, and one called fewer times, whose code
/// could not have paid for its compile, is not compiled. `TSUN_DERE_WAIT=n`: at its nth call (the
/// tests' executors: 2).
pub fn callee_calls() -> u32 {
    std::env::var("TSUN_DERE_WAIT").ok().and_then(|v| v.parse::<u32>().ok()).filter(|n| *n > 0).unwrap_or(CALLEE_CALLS)
}

/// `callee_calls` without `TSUN_DERE_WAIT`.
const CALLEE_CALLS: u32 = 10_000;

/// Installed as `JIT_WAIT`: how many calls of `p` the VM counts before it asks `compile`
/// (`tsundere_core::vm::JIT_WAIT`). A function `plan::analyze` would refuse for sure (no typed
/// instruction: `plan::may_compile`) is never compiled (`JIT_NEVER`). One with a loop is compiled at
/// its first call: compiled code is entered only at a function's start, so its loop would run
/// interpreted to its end. Any other at its `CALLS`th call (`TSUN_DERE_WAIT=n` sets it): a function
/// called once, as start-up code is, is not compiled at all. `TSUN_DERE_ALL=1`: every function at
/// its first call.
///
/// # Safety
///
/// `p` is a live proto of a loaded module.
pub unsafe fn wait(p: *const tsundere_core::vm::Proto) -> u32 {
    let p = unsafe { &*p };
    if std::env::var_os("TSUN_DERE_ALL").is_some() {
        return 1;
    }
    if !plan::may_compile(p) {
        return tsundere_core::vm::JIT_NEVER;
    }
    if plan::has_loop(p) { 1 } else { calls() }
}

/// The calls a function with no loop waits for (`wait`), and the calls code made at a function's
/// first call counts before the function is compiled again (`tier`): enough for the sites of its
/// usual paths to have run, so their caches tell what they see.
const CALLS: u32 = 50;

/// What code made at a function's first call (one with a loop, a small callee: nothing of it had
/// run, so every site is compiled for whatever may come) calls at its `calls`th entry: the
/// function is compiled again, from what its sites saw by now (`plan::warm`), and the new code's
/// entry is what the caller goes on to; 0 when it could not be, or when nothing it was compiled
/// from changed (`unchanged`): the code stays, and asks again later.
extern "C" fn tier(p: *mut Proto) -> usize {
    if let Some(wait) = unsafe { unchanged(p) } {
        if env("TSUN_DERE_LOG") && wait <= 2 * calls() as usize {
            eprintln!("tsundere-jit: {} was called {} times: nothing it was compiled from changed, its code kept", unsafe { &(*p).name }, calls());
        }
        return 0;
    }
    if env("TSUN_DERE_LOG") {
        eprintln!("tsundere-jit: {} was called {} times: compiled again from what its sites saw", unsafe { &(*p).name }, calls());
    }
    match unsafe { compile_again(p) } {
        Some(entry) => {
            unsafe { interp::jit::replace_compiled(p, entry) };
            entry as usize
        }
        None => 0,
    }
}

/// Whether `p`, whose code made at its first call counted its entries, is still as that code was
/// compiled from (`First`): no site took another form, slot or shape, none marked a miss, none of
/// its typed callees got code, no site is ready to have its callees compiled in. Compiled again, the function would be the same code but for the
/// sites that have not run, which it makes the handler's call alone (`plan::warm`: smaller code,
/// the same speed on the paths that ran). So it is not: its code counts that many entries more
/// (twice the last count, up to 64 times `calls`) and asks again, the number returned.
/// `TSUN_DERE_UNCHANGED=1`: compiled again all the same (a comparison).
unsafe fn unchanged(p: *mut Proto) -> Option<usize> {
    // A site whose callees are ready to be compiled in (`has_inline_candidates`: the sites'
    // records, which are not in the bytecode) is a change too.
    if env("TSUN_DERE_UNCHANGED") || has_inline_candidates(unsafe { &*p }) {
        return None;
    }
    WATCH.with(|w| {
        let mut w = w.borrow_mut();
        let first = w.get_mut(&(p as usize))?.first.as_mut()?;
        // SAFETY: functions of the module, which live as long as `p`.
        if !same_sites(&first.code, unsafe { &(*p).code }) || first.callees.iter().any(|&f| interp::jit::compiled(unsafe { &*f }).1.is_some()) {
            return None;
        }
        if !core::mem::take(&mut first.pending) {
            first.wait = (first.wait * 2).min(calls() as usize * 64);
        }
        // SAFETY: the word the code counts its entries in, which lives as long as the code.
        unsafe { *first.count = first.wait };
        Some(first.wait)
    })
}

/// Whether the bytecode `now` holds what `was` held of everything the plan and the code generator
/// read: every instruction's words, but the last word of a `GetPropProto`, the prototype epoch its
/// cache was filled under, which compiled code reads where it runs (a cache filled again after a
/// prototype changed, with the same shape and slot).
fn same_sites(was: &[u32], now: &[u32]) -> bool {
    use tsundere_core::opcode::{self, Op};
    let mut pc = 0;
    while pc < now.len() {
        let len = opcode::len(opcode::op_of(opcode::generic(now[pc])));
        let (a, b) = (&was[pc..pc + len], &now[pc..pc + len]);
        let epoch = opcode::decode(b[0] & 0xff) == Some(Op::GetPropProto) && a[0] == b[0];
        if a != b && !(epoch && a[..len - 1] == b[..len - 1]) {
            return false;
        }
        pc += len;
    }
    true
}

/// `p`, compiled before, compiled again (`tier`, `left`), whatever its typed share is now: its
/// code stays in use when no new code replaces it, and that code is the one made for what had not
/// happened, which leaves at each guess its sites now fail (a field read that meets ordinary
/// objects: compiled again, it is its slow path, `GetPropN` once the site turned into one). A
/// function refused for another reason keeps its code.
///
/// # Safety
///
/// As `compile`.
unsafe fn compile_again(p: *mut Proto) -> Option<JitEntry> {
    let before = plan::FORCED.replace(p);
    let entry = unsafe { compile_in(p, true) }.entry;
    plan::FORCED.set(before);
    entry
}

/// What code calls at its `calls`th entry (and later ones, four times as far apart each) when a
/// site of it may have its callees compiled in later (`Plan::inline_pending`: it had no record
/// yet, or was not called as often as compiling the bodies is worth, `inline::hot`), or be found
/// to call a builtin compiled code reads itself (`Plan::quick_open`): the function
/// compiled again, as `tier` does, when one of its sites is ready now (`inline::worth`); else
/// nothing (0), the code stays, and its count starts again.
extern "C" fn retier(p: *mut Proto) -> usize {
    if has_inline_candidates(unsafe { &*p }) {
        let again = WATCH.with(|w| {
            let mut w = w.borrow_mut();
            let Some(rec) = w.get_mut(&(p as usize)) else { return false };
            rec.retiers += 1;
            rec.retiers <= RECOMPILES && !rec.generic.contains(&usize::MAX)
        });
        if again {
            return tier(p);
        }
        return 0;
    }
    WATCH.with(|w| {
        let mut w = w.borrow_mut();
        let Some(rec) = w.get_mut(&(p as usize)) else { return };
        rec.wait = rec.wait.max(calls() as usize).saturating_mul(4);
        if let Some(at) = rec.countdown
            && rec.wait <= RETIER_MOST
        {
            // SAFETY: the newest code's word, which lives as long as the code.
            unsafe { *at = rec.wait };
        }
    });
    0
}

/// Whether compiling `p` again now would compile into it a callee its newest code does not have:
/// a site of it its newest code does not inline saw functions it may inline and called them as
/// often as that is worth (`inline::worth`); or a site of it or of its bodies that the newest code
/// calls through the VM was found to call a builtin compiled code reads itself (`Plan::quick`).
/// What a recompile reads besides `p.code`: the sites' records (`inline::Seen`), a table of the
/// JIT's own. Cheap: a walk of the code and a lookup a call site; it borrows `WATCH`, so it is
/// called with no borrow of it held.
pub(crate) fn has_inline_candidates(p: &Proto) -> bool {
    let (done, open) = WATCH.with(|w| w.borrow().get(&(p as *const Proto as usize)).map(|r| (r.inlined_now.clone(), r.quick_open.clone())).unwrap_or_default());
    // SAFETY: the functions of the newest code's bodies are held (`inline::hold`).
    (inline::on() && inline::worth(p, &done)) || open.iter().any(|&(f, pc)| inline::native_at(unsafe { &*(f as *const Proto) }, pc).is_some_and(|m| m.is_some()))
}

/// The most entries code counts before it asks `retier` once more.
const RETIER_MOST: usize = 1 << 20;

fn calls() -> u32 {
    static N: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("TSUN_DERE_WAIT").ok().and_then(|v| v.parse::<u32>().ok()).filter(|n| *n > 0).unwrap_or(CALLS))
}

/// What compiling a function gave: its entry, or why there is none; its typed instructions, and
/// how many of them compiled code runs; the machine code's bytes, the time it took.
pub struct Report {
    pub entry: Option<JitEntry>,
    pub typed: usize,
    pub typed_compiled: usize,
    pub bytes: usize,
    pub ms: f64,
    pub refused: Option<String>,
}

/// `compile`, with what it gave: for a tool that compiles every function of a loaded module ahead of
/// time (`tsun-dev verify --jit`). The entry is not recorded on the proto.
///
/// # Safety
///
/// As `compile`: `p` is a live proto of a loaded module.
pub unsafe fn report(p: *mut Proto) -> Report {
    unsafe { compile_in(p, false) }
}

/// `compile` (`record`: the typed functions its calls call, compiled first, are recorded on their
/// protos, as `JIT_COMPILE` would) or `report` (nothing recorded: every function is compiled on its
/// own).
unsafe fn compile_in(p: *mut Proto, record: bool) -> Report {
    JIT.with(|j| {
        let mut j = j.borrow_mut();
        let jit = j.get_or_insert_with(|| {
            Jit::new()
                // Said once whatever the switches: a JIT that was meant to run and does not is a
                // host's build or signing to fix, and nothing else shows it. Kept for
                // `unavailable` too: a host whose stderr goes nowhere (a phone) asks.
                .map_err(|e| {
                    eprintln!("tsundere-jit: {e}: everything runs interpreted");
                    let _ = UNAVAILABLE.set(e);
                })
                .ok()
        });
        match jit.as_mut() {
            Some(jit) => jit.compile(unsafe { &*p }, record),
            None => Report { entry: None, typed: 0, typed_compiled: 0, bytes: 0, ms: 0.0, refused: Some("no Cranelift on this host".into()) },
        }
    })
}

/// Why the JIT could not start (no executable memory: a hardened runtime without the JIT
/// entitlement, a system that refuses W^X mappings), the first time it was asked to; `None` while
/// it has not failed. Everything then runs interpreted.
static UNAVAILABLE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// `UNAVAILABLE`, for `tsundere_vm::info`. The JIT starts at its first compile, not before: until
/// then this is `None` whatever will happen.
pub fn unavailable() -> Option<&'static str> {
    UNAVAILABLE.get().map(String::as_str)
}

/// The name of the function of the VM at `addr`, which compiled code calls as a symbol of the
/// module, resolved to the address (`Jit::new`).
fn symbol(addr: usize) -> String {
    format!("vm_{addr:x}")
}

/// An environment switch is on: set, and not `0`.
fn env(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| v != "0")
}

// The crate's own slow paths, which compiled code calls by address (`codegen::Fns`); the VM's
// are `tsundere_core::interp::jit`'s.

/// `ModF`.
extern "C" fn h_fmod(x: f64, y: f64) -> f64 {
    interp::remf(Value::number(x), Value::number(y)).as_double()
}

/// `ToI32` on a double.
extern "C" fn h_to_int32(x: f64) -> i32 {
    number::to_int32(x)
}

/// `MulWrap` when the product is past 2^53.
extern "C" fn h_mul_wrap(x: i32, y: i32) -> i32 {
    interp::mul_wrap(x, y)
}

/// `Math.sin` / `Math.cos`: the builtins' functions (`builtins/math.rs`), so a result is the same bits.
extern "C" fn h_sin(x: f64) -> f64 {
    libm::sin(x)
}

extern "C" fn h_cos(x: f64) -> f64 {
    libm::cos(x)
}

/// The `TSUN_DERE_FUEL` counters: instruction boundaries, and guards (`codegen::Fuel`).
static mut FUEL: i64 = 0;
static mut GUARDS: i64 = 3;

// ---------------------------------------------------------------------------------------------
// Counting (`TSUN_DERE_COUNT=1`): how often compiled code leaves, or asks the VM, at each site.

/// Whether compiled code counts its sites (read once).
fn counting() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| env("TSUN_DERE_COUNT"))
}

struct Site {
    func: String,
    pc: usize,
    what: &'static str,
    op: &'static str,
    count: Box<u64>,
}

static SITES: std::sync::Mutex<Vec<Site>> = std::sync::Mutex::new(Vec::new());

/// A counter for a site, which compiled code increments: printed when the process ends.
fn count_site(func: &str, pc: usize, what: &'static str, op: &'static str) -> *mut u64 {
    let mut sites = SITES.lock().unwrap();
    if sites.is_empty() {
        unsafe extern "C" {
            fn atexit(f: extern "C" fn()) -> i32;
        }
        unsafe { atexit(print_counts) };
        // `TSUN_DERE_COUNT=<file>`: the report written there every few seconds too, for a host
        // that ends without running its `atexit` functions (one a test's time limit stops); and
        // every site's count so far in `<file>.<n>`, a snapshot each time (tab-separated: the
        // count, the function, the pc, the opcode, what), so that two of them give a span of the
        // run alone (a game's frames without its loading).
        if let Ok(path) = std::env::var("TSUN_DERE_COUNT")
            && path.len() > 1
        {
            std::thread::spawn(move || {
                for n in 1.. {
                    std::thread::sleep(std::time::Duration::from_secs(5));
                    let _ = std::fs::write(&path, counts_report());
                    let Ok(sites) = SITES.lock() else { continue };
                    let all: String = sites.iter().filter(|s| *s.count > 0).map(|s| format!("{}\t{}\t{}\t{}\t{}\n", s.count, s.func, s.pc, s.op, s.what)).collect();
                    drop(sites);
                    let _ = std::fs::write(format!("{path}.{n}"), all);
                }
            });
        }
    }
    let mut count = Box::new(0u64);
    let at = &mut *count as *mut u64;
    sites.push(Site { func: func.to_string(), pc, what, op, count });
    at
}

/// `TSUN_DERE_SIZES=1`: what the code is made of, by opcode, printed when the process ends: how
/// many instructions of each opcode were compiled and how much IR they were given, and the bytes
/// of machine code that share of the IR comes to (a function's entry, exits and shared blocks are
/// the line `(function)`).
pub(crate) fn sizes_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("TSUN_DERE_SIZES").is_some())
}

/// The parts of an instruction's code the size report tells apart (codegen, `mark`): its own
/// path; an exit to the interpreter; uncounted registers kept; a count given back; an edge's
/// conversions; and, of no instruction, a function's entry and its return.
pub(crate) const PARTS: [&str; 7] = ["own", "exit", "keep", "release", "edge", "entry", "return"];
pub(crate) const PART_EXIT: u32 = 1;
pub(crate) const PART_KEEP: u32 = 2;
pub(crate) const PART_RELEASE: u32 = 3;
pub(crate) const PART_EDGE: u32 = 4;
pub(crate) const PART_ENTRY: u32 = 5;
pub(crate) const PART_RETURN: u32 = 6;

#[derive(Default)]
struct Sizes {
    /// Machine code bytes by mark (`Gen::mark`: an opcode and 1 in the low byte, the part above),
    /// `u32::MAX` what no mark covers (the frame's set-up, the padding).
    by_loc: std::collections::HashMap<u32, u64>,
    /// The IR instructions the generator made (before Cranelift's passes), by the same marks:
    /// what compiling takes time by.
    ir_by_loc: std::collections::HashMap<u32, u64>,
    by_op: std::collections::HashMap<&'static str, (u64, u64)>,
    ir: u64,
    bytes: u64,
    functions: u64,
}

static SIZES: std::sync::Mutex<Option<Sizes>> = std::sync::Mutex::new(None);

fn sizes<R>(f: impl FnOnce(&mut Sizes) -> R) -> R {
    let mut g = SIZES.lock().unwrap();
    if g.is_none() {
        unsafe extern "C" {
            fn atexit(f: extern "C" fn()) -> i32;
        }
        unsafe { atexit(print_sizes) };
        *g = Some(Sizes::default());
    }
    f(g.as_mut().unwrap())
}

pub(crate) fn size_of_op(op: &'static str, ir: usize) {
    sizes(|s| {
        let e = s.by_op.entry(op).or_default();
        e.0 += 1;
        e.1 += ir as u64;
    })
}

/// Machine code of a function compiled: `bytes` of it made under the mark `loc`.
pub(crate) fn size_of_loc(loc: u32, bytes: usize) {
    sizes(|s| *s.by_loc.entry(loc).or_default() += bytes as u64)
}

/// A function compiled: all its IR and its machine code.
pub(crate) fn size_of_function(ir: usize, bytes: usize) {
    sizes(|s| {
        s.ir += ir as u64;
        s.bytes += bytes as u64;
        s.functions += 1;
    })
}

/// What `TSUN_DERE_COUNT` and `TSUN_DERE_SIZES` print when the process ends, printed now: for a
/// host that ends with `std::process::exit`, which on Windows runs no `atexit` function.
pub fn print_reports() {
    if counting() && !SITES.lock().unwrap().is_empty() {
        print_counts();
    }
    if sizes_on() {
        print_sizes();
    }
}

extern "C" fn print_sizes() {
    let Ok(g) = SIZES.lock() else { return };
    let Some(s) = g.as_ref() else { return };
    let per_ir = s.bytes as f64 / s.ir.max(1) as f64;
    let in_ops: u64 = s.by_op.values().map(|e| e.1).sum();
    let n_ops: u64 = s.by_op.values().map(|e| e.0).sum();
    eprintln!(
        "tsundere-jit: sizes: {} functions, {} instructions, {} IR instructions, {} bytes ({per_ir:.2} bytes an IR instruction, {:.0} bytes an instruction)",
        s.functions, n_ops, s.ir, s.bytes, s.bytes as f64 / n_ops.max(1) as f64
    );
    let mut v: Vec<(&&'static str, &(u64, u64))> = s.by_op.iter().collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.1.1));
    eprintln!("tsundere-jit: sizes: {:>10} {:>6} {:>9} {:>8}  opcode", "bytes", "share", "compiled", "bytes each");
    let line = |name: &str, n: u64, ir: u64| {
        let bytes = ir as f64 * per_ir;
        eprintln!("tsundere-jit: sizes: {:>10.0} {:>5.1}% {:>9} {:>8.0}  {name}", bytes, 100.0 * bytes / s.bytes.max(1) as f64, n, bytes / n.max(1) as f64);
    };
    line("(function)", s.functions, s.ir.saturating_sub(in_ops));
    for (name, (n, ir)) in v.into_iter().take(60) {
        line(name, *n, *ir);
    }
    // The machine code itself, by what it was made for (the lines above share the bytes out by
    // IR instructions made, which the optimiser then moves, merges and copies).
    let total = s.bytes.max(1) as f64;
    let name_of = |loc: u32| -> String {
        if loc == u32::MAX {
            return "(frame, padding)".to_string();
        }
        let (op, part) = (loc & 0xff, (loc >> 8) as usize);
        let op = if op == 0 { "(function)" } else { tsundere_core::interp::OP_NAMES.get(op as usize - 1).copied().unwrap_or("?") };
        format!("{op}: {}", PARTS.get(part).copied().unwrap_or("?"))
    };
    for (what, by, total) in [("bytes", &s.by_loc, total), ("made IR", &s.ir_by_loc, s.ir_by_loc.values().sum::<u64>().max(1) as f64)] {
        let mut parts: std::collections::HashMap<&str, u64> = std::collections::HashMap::new();
        let mut ops: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
        for (&loc, &b) in by {
            let part = if loc == u32::MAX { "(frame, padding)" } else { PARTS.get((loc >> 8) as usize).copied().unwrap_or("?") };
            *parts.entry(part).or_default() += b;
            let op = name_of(loc);
            *ops.entry(op.split(':').next().unwrap().to_string()).or_default() += b;
        }
        let table = |head: &str, mut v: Vec<(String, u64)>, most: usize| {
            v.sort_by_key(|e| std::cmp::Reverse(e.1));
            eprintln!("tsundere-jit: {what} {head}:");
            for (name, b) in v.into_iter().take(most) {
                eprintln!("tsundere-jit: {what}: {b:>10} {:>5.1}%  {name}", 100.0 * b as f64 / total);
            }
        };
        table("by part", parts.into_iter().map(|(k, v)| (k.to_string(), v)).collect(), 10);
        table("by opcode, every part", ops.into_iter().collect(), 30);
        table("by opcode and part", by.iter().map(|(&l, &b)| (name_of(l), b)).collect(), 40);
    }
}

extern "C" fn print_counts() {
    eprint!("{}", counts_report());
}

/// The busiest sites, and the functions they are in by their totals.
fn counts_report() -> String {
    use std::fmt::Write;
    let Ok(sites) = SITES.lock() else { return String::new() };
    let mut v: Vec<&Site> = sites.iter().filter(|s| *s.count > 0).collect();
    v.sort_by_key(|s| std::cmp::Reverse(*s.count));
    let total: u64 = v.iter().map(|s| *s.count).sum();
    let mut out = String::new();
    let _ = writeln!(out, "tsundere-jit: {total} passes through the VM or out of compiled code, by site:");
    for s in v.iter().take(60) {
        let _ = writeln!(out, "{:>12}  {} pc {} {} ({})", s.count, s.func, s.pc, s.op, s.what);
    }
    let mut funcs: std::collections::HashMap<&str, u64> = std::collections::HashMap::new();
    for s in &v {
        *funcs.entry(s.func.as_str()).or_default() += *s.count;
    }
    let mut f: Vec<(&str, u64)> = funcs.into_iter().collect();
    f.sort_by_key(|x| std::cmp::Reverse(x.1));
    let _ = writeln!(out, "by function:");
    for (name, n) in f.iter().take(40) {
        let _ = writeln!(out, "{n:>12}  {name}");
    }
    out
}

// ---------------------------------------------------------------------------------------------
// `TSUN_DERE_PERFMAP=1`: each compiled function's code named in `/tmp/perf-<pid>.map`, the file
// Linux `perf` reads to name the samples in code it has no symbols for (a profile of compiled
// code by function). Elsewhere the file is written too, and nothing reads it.

/// Whether compiled functions are named for `perf` (read once).
fn perf_map() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| env("TSUN_DERE_PERFMAP"))
}

fn write_perf_map(at: usize, size: usize, name: &str) {
    use std::io::Write;
    let path = std::env::temp_dir().join(format!("perf-{}.map", std::process::id()));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{at:x} {size:x} dere:{name}");
    }
}

// ---------------------------------------------------------------------------------------------
// The compiler state (one per process, like the VM)

thread_local! {
    /// Made at the first request; `Some(None)` when Cranelift could not be set up.
    static JIT: RefCell<Option<Option<Jit>>> = const { RefCell::new(None) };
}

struct Jit {
    module: JITModule,
    ctx: Context,
    fctx: FunctionBuilderContext,
    fuel: Option<codegen::Fuel>,
    log: bool,
    clif: bool,
    /// How many callees' compiles the one under way is inside (`EAGER_DEPTH`).
    depth: usize,
}

/// The most callees compiled ahead of their caller one inside another.
const EAGER_DEPTH: usize = 4;

/// Cranelift's compile runs on a stack of `COMPILE_STACK` bytes of its own when the caller's has
/// less than `COMPILE_RED_ZONE` left. Its rewriting recurses (up to 5 levels, `REWRITE_LIMIT` in
/// its egraph), and a build of it without LTO gives each level a frame of about 370 KB on x64
/// (`constructor_simplify`, generated code; measured on Linux): a function's compile can need 2
/// MB, which a 1 MB main thread (Windows) does not have even near the bottom of its stack
/// (`tsundere-vm`'s doctests, which link without LTO, overflowed in 21 of 37 under
/// `TSUN_DERE_ALL=1`). With LTO a level is about 13 KB.
const COMPILE_RED_ZONE: usize = 2560 << 10;
const COMPILE_STACK: usize = 4 << 20;

impl Jit {
    fn new() -> Result<Jit, String> {
        // Stack probes: a frame larger than a page touches each page on the way down, as a
        // thread's guard page needs (Windows commits the stack page by page; a large function's
        // spill slots can pass one).
        // Cranelift's verifier checks every function's IR before compiling it, a debugging aid
        // that took a quarter of the compile time: on in the test modes (`TSUN_DERE_ALL`, which the
        // net runs every case under, and `TSUN_DERE_FUEL`), with `TSUN_DERE_VERIFY=1` and in a
        // debug build; off otherwise.
        let verify = cfg!(debug_assertions) || env("TSUN_DERE_VERIFY") || std::env::var_os("TSUN_DERE_ALL").is_some() || std::env::var_os("TSUN_DERE_FUEL").is_some();
        let flags = [
            ("opt_level", "speed"),
            ("enable_probestack", "true"),
            ("probestack_strategy", "inline"),
            ("log2_min_function_alignment", "6"),
            ("enable_verifier", if verify { "true" } else { "false" }),
        ];
        let mut jb = JITBuilder::with_flags(&flags, default_libcall_names()).map_err(|e| e.to_string())?;
        // The functions of the VM compiled code calls, by the names `symbol` gives their addresses.
        jb.symbol_lookup_fn(Box::new(|name| name.strip_prefix("vm_").and_then(|h| usize::from_str_radix(h, 16).ok()).map(|a| a as *const u8)));
        // Each function right after the last one, not in a mapping of its own (mem.rs).
        if mem::PACKED && !env("TSUN_DERE_SPREAD") {
            jb.memory_provider(Box::new(mem::Packed::new()?));
        }
        let module = JITModule::new(jb);
        let mut ctx = module.make_context();
        let clif = env("TSUN_DERE_CLIF");
        ctx.set_disasm(clif);
        let fuel = std::env::var("TSUN_DERE_FUEL").ok().map(|v| {
            let n = v.parse::<i64>().ok().filter(|n| *n > 0).unwrap_or_else(|| panic!("TSUN_DERE_FUEL: not a positive integer"));
            unsafe { FUEL = n };
            codegen::Fuel { counter: &raw mut FUEL, reset: n, guards: &raw mut GUARDS }
        });
        Ok(Jit {
            module,
            ctx,
            fctx: FunctionBuilderContext::new(),
            fuel,
            log: env("TSUN_DERE_LOG") || clif,
            clif,
            depth: 0,
        })
    }

    /// Cranelift refused `p`: it stays interpreted.
    fn refused(&mut self, p: &Proto, e: impl std::fmt::Debug, mut r: Report) -> Report {
        mem::seal();
        self.module.clear_context(&mut self.ctx);
        r.refused = Some(format!("cranelift: {e:?}"));
        if self.log {
            eprintln!("tsundere-jit: {} not compiled: cranelift: {e:?}", p.name);
        }
        r
    }

    fn compile(&mut self, p: &Proto, record: bool) -> Report {
        let t0 = Instant::now();
        let mut r = Report { entry: None, typed: plan::typed_in(p), typed_compiled: 0, bytes: 0, ms: 0.0, refused: None };
        // `TSUN_DERE_SKIP=a,b`: these functions stay interpreted (to price one function's code).
        if let Ok(skip) = std::env::var("TSUN_DERE_SKIP")
            && skip.split(',').any(|n| n == p.name)
        {
            r.refused = Some("TSUN_DERE_SKIP".to_string());
            return r;
        }
        // Whether it ran enough for its sites to tell anything: not code made at its first call.
        let first = WATCH.with(|w| w.borrow().get(&(p as *const Proto as usize)).is_none_or(|r| r.cells.is_empty()));
        let cold = first && (unsafe { wait(p) } == 1 || plan::FORCED.get() == p as *const Proto);
        plan::WARM.set(record && !cold && plan::guessing());
        // Code made at the first call counts its entries, to be made again (`tier`).
        let tier_at: Option<(*mut usize, usize)> =
            (record && cold && plan::guessing()).then(|| (Box::leak(Box::new(calls() as usize)) as *mut usize, tier as *const () as usize));
        // What the JIT knows of the function's inlined sites (`plan::Known`).
        let (known, names, wait) = WATCH.with(|w| {
            let w = w.borrow();
            let r = w.get(&(p as *const Proto as usize));
            let known = r
                .map(|r| plan::Known { generic: r.generic_inline.clone(), inlined: r.sites.iter().map(|s| s.0.clone()).collect(), none: r.generic.contains(&usize::MAX) })
                .unwrap_or_default();
            (known, r.map(|r| (r.vpcs.clone(), r.sites.clone())).unwrap_or_default(), r.map_or(0, |r| r.wait))
        });
        // The guesses given up for this function (`left`).
        let generic = WATCH.with(|w| w.borrow().get(&(p as *const Proto as usize)).map(|r| r.generic.clone()).unwrap_or_default());
        let analyzed = plan::GENERIC.with(|g| {
            let before = g.replace(generic);
            let plan = plan::analyze(p);
            g.replace(before);
            plan
        });
        let mut plan = match analyzed {
            Ok(plan) => plan,
            Err(why) => {
                if self.log {
                    eprintln!("tsundere-jit: {} not compiled: {why}", p.name);
                }
                r.refused = Some(why);
                return r;
            }
        };
        // The callees compiled into it (`plan::inline`).
        if record {
            plan::KNOWN.with(|k| *k.borrow_mut() = known);
            plan::plan_inlines(&mut plan, p);
        }
        // Code with a site whose callees may be compiled in later counts its entries too, and asks
        // `retier` at the end of the count.
        let tier_at = tier_at.or_else(|| {
            (record && plan.inline_pending).then(|| (Box::leak(Box::new(wait.max(calls() as usize))) as *mut usize, retier as *const () as usize))
        });
        // The typed functions its calls call that no closure was made of yet (declared further on
        // in the module): compiled first, so that a call enters their code at an address known
        // here (codegen, `static_entry`). Each is recorded tried before it is compiled, so a
        // recursion through them compiles each once; a few levels deep at most.
        if record && self.depth < EAGER_DEPTH {
            let mut callees: Vec<*mut Proto> = plan.direct.values().filter_map(|d| d.callee).filter(|&f| !core::ptr::eq(f, p) && !interp::jit::compiled(unsafe { &*f }).0).collect();
            callees.sort_unstable();
            callees.dedup();
            for f in callees {
                // SAFETY: a function of the module no closure of which exists (not tried).
                unsafe { interp::jit::set_compiled(f, None) };
                self.depth += 1;
                let entry = self.compile(unsafe { &*f }, true).entry;
                self.depth -= 1;
                unsafe { interp::jit::set_compiled(f, entry) };
            }
        }
        // What code made at the first call is compiled from, which `tier` compares with what is
        // there then (`unchanged`).
        let mut first = tier_at.filter(|t| t.1 == tier as *const () as usize).map(|(count, _)| First {
            code: p.code.clone(),
            callees: plan.direct.values().filter_map(|d| d.callee).filter(|&f| !core::ptr::eq(f, p) && interp::jit::compiled(unsafe { &*f }).1.is_none()).collect(),
            count,
            wait: calls() as usize,
            pending: plan.inline_pending,
        });
        let t1 = Instant::now();
        // `JitEntry`: (base, vm) -> the instruction index.
        let mut sig = self.module.make_signature();
        sig.params.extend([AbiParam::new(I64), AbiParam::new(I64)]);
        sig.returns.push(AbiParam::new(I32));
        let id = match self.module.declare_anonymous_function(&sig) {
            Ok(id) => id,
            Err(e) => return self.refused(p, e, r),
        };
        self.ctx.func.signature = sig;
        self.ctx.func.name = UserFuncName::user(0, id.as_u32());
        // `clear_context` turns the disassembly off: every function's machine code is printed.
        self.ctx.set_disasm(self.clif);
        let fns = codegen::Fns {
            fmod: h_fmod as *const () as usize,
            to_int32: h_to_int32 as *const () as usize,
            mul_wrap: h_mul_wrap as *const () as usize,
            sin: h_sin as *const () as usize,
            cos: h_cos as *const () as usize,
        };
        let config = self.module.target_config();
        // The function's own code, which a typed function's call of itself enters directly.
        let self_ref = self.module.declare_func_in_func(id, &mut self.ctx.func);
        // The word the code reads at its entry: 0, or the entry of the code that replaced it.
        let cell: *mut usize = Box::leak(Box::new(0usize));
        let made = {
            let b = cranelift_frontend::FunctionBuilder::new(&mut self.ctx.func, &mut self.fctx);
            codegen::Gen::new(b, p, &plan, fns, self.fuel, config.default_call_conv, Some(self_ref), &mut self.module, cell, tier_at).with_names(names.0, names.1).run(config)
        };
        if sizes_on() {
            let f = &self.ctx.func;
            sizes(|s| {
                for b in f.layout.blocks() {
                    for i in f.layout.block_insts(b) {
                        let loc = f.srcloc(i);
                        *s.ir_by_loc.entry(if loc.is_default() { u32::MAX } else { loc.bits() }).or_default() += 1;
                    }
                }
            });
        }
        let t2 = Instant::now();
        let (module, ctx) = (&mut self.module, &mut self.ctx);
        if let Err(e) = stacker::maybe_grow(COMPILE_RED_ZONE, COMPILE_STACK, || module.define_function(id, ctx)) {
            return self.refused(p, e, r);
        }
        if self.clif {
            eprintln!("tsundere-jit: {} after optimisation:\n{}", p.name, self.ctx.func.display());
            if let Some(vcode) = self.ctx.compiled_code().and_then(|c| c.vcode.as_ref()) {
                eprintln!("tsundere-jit: {} machine code:\n{vcode}", p.name);
            }
        }
        let size = self.ctx.compiled_code().map_or(0, |c| c.code_info().total_size);
        if sizes_on() {
            size_of_function(self.ctx.func.dfg.num_insts(), size as usize);
            if let Some(c) = self.ctx.compiled_code() {
                let mut marked = 0;
                for l in c.buffer.get_srclocs_sorted() {
                    let n = (l.end - l.start) as usize;
                    let loc = if l.loc.is_rel() { l.loc.as_rel().expand(self.ctx.func.params.base_srcloc()) } else { l.loc.as_abs() };
                    size_of_loc(if loc.is_default() { u32::MAX } else { loc.bits() }, n);
                    marked += n;
                }
                size_of_loc(u32::MAX, (size as usize).saturating_sub(marked));
            }
        }
        self.module.clear_context(&mut self.ctx);
        if let Err(e) = self.module.finalize_definitions() {
            return self.refused(p, e, r);
        }
        let code = self.module.get_finalized_function(id);
        r.entry = Some(unsafe { core::mem::transmute::<*const u8, JitEntry>(code) });
        if record {
            WATCH.with(|w| {
                let mut w = w.borrow_mut();
                let rec = w.entry(p as *const Proto as usize).or_default();
                // Every version before this one goes on to it.
                for &old in &rec.cells {
                    // SAFETY: a word a version of the code reads, which lives as long as the code.
                    unsafe { *old = code as usize };
                }
                rec.cells.push(cell);
                rec.hits = vec![0; made.spec.len()];
                rec.spec = made.spec.iter().map(|s| s.0).collect();
                rec.with = made.spec.into_iter().map(|s| s.1).collect();
                rec.vpcs = made.vpcs;
                rec.sites = made.sites;
                inline::hold(&plan);
                rec.countdown = tier_at.filter(|t| t.1 == retier as *const () as usize).map(|t| t.0);
                rec.inlined_now = plan.inlines.keys().copied().collect();
                rec.quick_open = plan::quick_open_of(&plan, p);
                rec.first = first.take();
            });
        }
        if perf_map() {
            write_perf_map(code as usize, size as usize, &p.name);
        }
        let (typed, covered) = plan.counts();
        r.typed_compiled = typed;
        r.bytes = size as usize;
        r.ms = (Instant::now() - t0).as_secs_f64() * 1000.0;
        if self.log {
            let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.0;
            eprintln!(
                "tsundere-jit: compiled {} ({} words, {covered} instructions, {typed} typed -> {size} bytes) in {:.3} ms (analysis {:.3}, IR {:.3}, cranelift {:.3}); leaves at {}{}{}",
                p.name,
                p.code.len(),
                r.ms,
                ms(t0, t1),
                ms(t1, t2),
                ms(t2, Instant::now()),
                plan.exits(self.fuel.is_some()),
                match plan::describe_inlines(&plan) {
                    d if d.is_empty() => String::new(),
                    d => format!("; inlined ({} instructions): {d}", plan::inlined(&plan)),
                },
                match plan::describe_quick(&plan) {
                    d if d.is_empty() => String::new(),
                    d => format!("; reads: {d}"),
                },
            );
        }
        r
    }
}
