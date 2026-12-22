//! Inlined callees (docs/jit.md, "Inlined callees"): what the call sites of compiled code saw at
//! run time, and which of the functions they called are compiled into their callers.
//!
//! A `Call` or `CallM` whose callee compiled code does not know when it is compiled (a method, a
//! handler called as a value) is the VM's call (codegen, `call_up`). On that path compiled code
//! records the function of the closure it calls (`Seen`, one per site of a function, shared by
//! every version of its code and every copy of it inlined elsewhere). The function compiled again
//! (at its 50th call, `tier`; after a guess failed too often, `left`; or once at its 50th call
//! when it was compiled from the interpreter, `retier`) compiles the callee of a site that saw
//! at most `WIDTH` functions, each small enough, into its own code behind a test of the
//! closure's function (`plan::inline`, codegen `inline`): the call as written is what follows a
//! closure of any other.

use std::cell::RefCell;
use std::collections::HashMap;
use tsundere_core::vm::Proto;

/// What a call site saw: the functions (`Proto`s, by address) of the closures it called, `first`
/// the first of them, then up to `WIDTH - 1` more; `over` once there were more than that, or the
/// site called anything that is no closure (a native, a bound function, a proxy: it is the VM's
/// call for good); `calls`, the closures the VM called there (codegen, `record_callee`); `quick`,
/// the mark of the first callee that was no closure when it was a builtin whose call compiled code
/// makes itself (`vmj::quick_mark`: `Map.prototype.get`, ...; docs/jit.md, "Reads of a map").
#[repr(C)]
pub struct Seen {
    pub first: usize,
    pub over: usize,
    pub calls: usize,
    pub more: [usize; WIDTH - 1],
    pub quick: usize,
}

/// A record with nothing in it, or one that inlines nothing from now on (`over`).
const EMPTY: Seen = Seen { first: 0, over: 0, calls: 0, more: [0; WIDTH - 1], quick: 0 };
const OVER: Seen = Seen { over: 1, ..EMPTY };

/// The most functions an inlined site tests its callee against, one body each.
pub const WIDTH: usize = 4;

thread_local! {
    /// The sites' records, by function and pc; they live as long as the process (compiled code
    /// holds their addresses, and code is never freed).
    static SEEN: RefCell<HashMap<(usize, usize), *mut Seen>> = RefCell::new(HashMap::new());
}

thread_local! {
    /// The functions whose bodies compiled code holds, behind a test of their address: their
    /// modules are never freed while the VM lives (`forget`), as code is not.
    static HELD: RefCell<std::collections::HashSet<usize>> = RefCell::new(std::collections::HashSet::new());
}

/// The functions of the bodies of `plan`, down every level, held from now on (`HELD`).
pub fn hold(plan: &crate::plan::Plan) {
    for b in plan.inlines.values().flat_map(|s| &s.bodies) {
        HELD.with(|h| h.borrow_mut().insert(b.proto as usize));
        hold(&b.plan);
    }
}

/// `tsundere_core::vm::JIT_FORGET`. The functions at the addresses of `range` are about to be
/// freed: false when one of them is held (its module stays loaded); else the records of their
/// sites are dropped (a function loaded later at such an address starts with none), and a site
/// of another function that saw one of them inlines nothing from now on (`over`). Every function
/// (`None`, the VM dropped): every record emptied and nothing held, since no code made so far
/// runs again.
///
/// # Safety
///
/// Called by the VM, on its thread, with no compiled code of the functions concerned running.
pub unsafe fn forget(range: Option<core::ops::Range<usize>>) -> bool {
    let Some(range) = range else {
        HELD.with(|h| h.borrow_mut().clear());
        // SAFETY: records live as long as the process.
        SEEN.with(|s| s.borrow_mut().drain().for_each(|(_, at)| unsafe { *at = OVER }));
        return true;
    };
    if HELD.with(|h| h.borrow().iter().any(|f| range.contains(f))) {
        return false;
    }
    SEEN.with(|s| {
        let mut s = s.borrow_mut();
        s.retain(|(p, _), _| !range.contains(p));
        for &at in s.values() {
            // SAFETY: as above.
            let r = unsafe { &mut *at };
            if range.contains(&r.first) || r.more.iter().any(|f| range.contains(f)) {
                *r = OVER;
            }
        }
    });
    true
}

/// The record of the site at `pc` of `p`, made empty when there is none.
pub fn seen(p: &Proto, pc: usize) -> *mut Seen {
    SEEN.with(|s| *s.borrow_mut().entry((p as *const Proto as usize, pc)).or_insert_with(|| Box::leak(Box::new(EMPTY))))
}

/// What the record of the site at `pc` of `p` says of the native functions it called
/// (`Seen::quick`): `Some(Some(mark))`, it called one compiled code may call itself first;
/// `Some(None)`, it may still (no record, or one with nothing in it); `None`, it never will (it
/// called a closure, or another native first: its record is not kept for that from then on).
pub fn native_at(p: &Proto, pc: usize) -> Option<Option<u8>> {
    SEEN.with(|s| {
        let Some(&at) = s.borrow().get(&(p as *const Proto as usize, pc)) else { return Some(None) };
        // SAFETY: a record lives as long as the process.
        let r = unsafe { &*at };
        if r.quick != 0 {
            Some(Some(r.quick as u8))
        } else if r.over == 0 && r.first == 0 {
            Some(None)
        } else {
            None
        }
    })
}

/// What compiled code calls the first time a site that records (`Plan::record`) calls anything
/// but a closure (`f`, the callee's bits): the record is `over`, and names the builtin when it is
/// one whose call compiled code makes itself (`vmj::quick_mark`). Runs no code of the program and
/// releases nothing.
///
/// # Safety
///
/// `s` is a record `seen` made.
pub unsafe extern "C" fn record_other(s: *mut Seen, f: u64) {
    let s = unsafe { &mut *s };
    s.over = 1;
    if s.quick == 0 {
        s.quick = tsundere_core::interp::jit::quick_mark(f) as usize;
    }
}

/// Whether the site at `pc` of `p` has no record yet: it called no closure through the VM since
/// code that records was made.
pub fn seen_none(p: &Proto, pc: usize) -> bool {
    SEEN.with(|s| s.borrow().get(&(p as *const Proto as usize, pc)).is_none_or(|&at| unsafe { (*at).calls == 0 }))
}

/// The functions the site at `pc` of `p` called, in the order it met them, and the calls the VM
/// made there; `None` for a site that called more than `width()` functions, or has no record.
pub fn seen_at(p: &Proto, pc: usize) -> Option<(Vec<*const Proto>, usize)> {
    SEEN.with(|s| {
        let s = s.borrow();
        let at = *s.get(&(p as *const Proto as usize, pc))?;
        // SAFETY: a record lives as long as the process.
        let s = unsafe { &*at };
        if s.over != 0 || s.first == 0 {
            return None;
        }
        let fs: Vec<*const Proto> = core::iter::once(s.first).chain(s.more.iter().copied()).filter(|&f| f != 0).map(|f| f as *const Proto).collect();
        (fs.len() <= width()).then_some((fs, s.calls))
    })
}

/// Whether a site that made `calls` calls is worth compiling bodies of `instructions` instructions
/// for (`plan::inline`): compiling them again in the caller takes about 25 us an instruction
/// (events.ts: `touchEnd` 0.8 ms alone, 2.4 with 62 instructions of three callees), and a call
/// made in a body instead of the VM's call of compiled code saves 3 to 4 ns (a loop of `f(new
/// P(i, 1))`: 10.7 ns a call to 8.9; a method that reads and writes its object's field, 19.3 to
/// 15.4). So a site's callees are compiled into its caller once it made as many calls as that
/// compile is worth, 7000 an instruction: as many again are to come, at a guess. Before, events.ts
/// ran its first `main` 7 ms slower (61 to 68: 10 ms more compiling, of sites that run 22 000
/// times a run). `TSUN_DERE_LEFT=n` (the tests'): after `n` calls, whatever their size.
pub fn hot(calls: usize, instructions: usize) -> bool {
    match crate::left_n() {
        Some(n) => calls >= n as usize,
        None => calls >= HOT * instructions,
    }
}

/// `hot`'s calls an instruction.
pub const HOT: usize = 7000;

/// The most functions a site inlined is compiled for (`WIDTH`; `TSUN_DERE_INLINE_WIDTH=n`: fewer,
/// a measurement's switch). Read once.
pub fn width() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("TSUN_DERE_INLINE_WIDTH").ok().and_then(|v| v.parse().ok()).unwrap_or(WIDTH).min(WIDTH))
}

/// What compiled code calls when the site's callee is a closure of another function than its
/// record's first (and the record is not `over`): the function added, or `over` set when the
/// record is full. Runs no code of the program and releases nothing.
///
/// # Safety
///
/// `s` is a record `seen` made.
pub unsafe extern "C" fn record(s: *mut Seen, f: usize) {
    let s = unsafe { &mut *s };
    if s.first == 0 {
        s.first = f;
        return;
    }
    if s.first == f || s.more.contains(&f) {
        return;
    }
    match s.more.iter_mut().find(|x| **x == 0) {
        Some(x) => *x = f,
        None => s.over = 1,
    }
}

/// The `Call` and `CallM` sites of `p`: pc, arguments.
fn call_sites(p: &Proto) -> impl Iterator<Item = (usize, usize)> + '_ {
    use tsundere_core::opcode::{self, Op};
    let mut pc = 0;
    core::iter::from_fn(move || {
        while pc < p.code.len() {
            let w = opcode::generic(p.code[pc]);
            let at = pc;
            pc += opcode::len(opcode::op_of(w));
            if matches!(opcode::op_of(w), Op::Call | Op::CallM) {
                return Some((at, opcode::b(w)));
            }
        }
        None
    })
}

/// The functions of `fs` a site of `p` with `n` arguments may inline (`plan::inlinable`), and
/// whether it called them often enough for that (`hot`).
pub fn ready(p: &Proto, fs: &[*const Proto], calls: usize, n: usize) -> (Vec<*const Proto>, bool) {
    let ok: Vec<*const Proto> = fs.iter().copied().filter(|&f| crate::plan::inlinable(f, n, &[p as *const Proto])).collect();
    // SAFETY: a function some closure had, which lives as long as its module.
    let size: usize = ok.iter().map(|&f| crate::plan::instructions(unsafe { &*f })).sum();
    let hot = !ok.is_empty() && hot(calls, size);
    (ok, hot)
}

/// Whether a site of `p` its newest code does not inline (`done`: those it does, by pc) saw
/// functions it may inline, and called them often enough (`ready`): what makes compiling `p` again
/// worth it (`retier`).
pub fn worth(p: &Proto, done: &[usize]) -> bool {
    call_sites(p).any(|(pc, n)| !done.contains(&pc) && seen_at(p, pc).is_some_and(|(fs, calls)| ready(p, &fs, calls, n).1))
}

/// `TSUN_DERE_INLINE=0`: no callee is inlined and no site records its callees (a comparison).
/// Read once.
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("TSUN_DERE_INLINE").as_deref() != Ok("0") && crate::plan::guessing())
}
