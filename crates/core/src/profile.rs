//! A measuring build's counts and samples (feature `profile`, off in every shipped build): what
//! share of a host's frame the calls are, and which functions the time goes to (the second half
//! of this file, `TSUN_SAMPLE`).
//!
//! With `TSUN_CALLS_LOG` set, a line goes to stderr about once a second, from where the host
//! enters the VM:
//!
//! ```text
//! tsun calls/s: js 81234 (compiled 1200), native 40211, host 950
//! ```
//!
//! `js` are calls of JS functions from JS (those made by compiled code are also under
//! `compiled`), `native` calls of native functions (builtins and the host's), `host` calls the
//! host or a native function made of a JS function.

use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub(crate) static JS: AtomicU64 = AtomicU64::new(0);
pub(crate) static COMPILED: AtomicU64 = AtomicU64::new(0);
pub(crate) static NATIVE: AtomicU64 = AtomicU64::new(0);
pub(crate) static HOST: AtomicU64 = AtomicU64::new(0);

#[inline(always)]
pub(crate) fn count(c: &AtomicU64) {
    // One thread runs the engine: a load and a store, no locked instruction.
    c.store(c.load(Relaxed) + 1, Relaxed);
}

/// The counts so far: JS calls, those of them made by compiled code, native calls, calls from the
/// host's side.
pub fn counts() -> [u64; 4] {
    [JS.load(Relaxed), COMPILED.load(Relaxed), NATIVE.load(Relaxed), HOST.load(Relaxed)]
}

/// Prints the counts of the last second or more, when asked to (`TSUN_CALLS_LOG`).
pub(crate) fn tick() {
    use std::sync::OnceLock;
    use std::time::Instant;
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| std::env::var_os("TSUN_CALLS_LOG").is_some()) {
        return;
    }
    static mut LAST: Option<(Instant, [u64; 4])> = None;
    // SAFETY: the engine's thread only (the host's entry).
    unsafe {
        let now = Instant::now();
        let c = counts();
        match *(&raw const LAST) {
            None => *(&raw mut LAST) = Some((now, c)),
            Some((t, was)) => {
                let dt = now.duration_since(t).as_secs_f64();
                if dt >= 1.0 {
                    let per = |i: usize| ((c[i] - was[i]) as f64 / dt) as u64;
                    eprintln!("tsun calls/s: js {} (compiled {}), native {}, host {}", per(0), per(1), per(2), per(3));
                    *(&raw mut LAST) = Some((now, c));
                }
            }
        }
    }
}


// ---------------------------------------------------------------------------------------------
// Sampling (a measuring build's): which function runs, read by a thread of its own.
//
// `TSUN_SAMPLE=<µs>` starts, at the host's first entry, a thread that reads `CUR` every so often: the
// word the engine's thread keeps up to date with what runs. That is the JS function whose frame
// is the running one (its `Proto`), a native function while it runs (a builtin, a host function
// through the trampoline or its fast entry), the collector, the profiler's own work, or 0 when no
// VM code runs (the host's). The engine's thread writes it where the running frame changes (a
// call, a return, the unwinder, a generator's leave, a run's start and end) and around a native's
// call: nothing per instruction. A read lands on whatever ran at that instant, so a function's
// share of the samples is its share of the time without its callees (self time). The thread
// samples in bursts of several frames and sleeps a random while between (`sampler`).
//
// Every `STACK_EVERY`-th sample that falls in the VM also asks the engine's thread for its stack
// (`WANT`, a count): its next call, return or native return walks the frames (across the runs a
// native started, `ENTRIES`) and counts each function on them once, weighted by the asks since the
// last walk (inclusive time; the walk skids to that next event). Calls are counted exactly: a JS
// function's in its `Proto`, a native's in a table by its object.
//
// A `profile-ops` build also keeps the opcode of the instruction that runs (`OP`, a store by each
// handler) and counts the instructions by opcode; a sample that falls in JS code is counted under
// that opcode too, and a dump has an `op <name> <samples> <instructions>` line per opcode.
//
// A `profile-pairs` build also counts which instruction follows which, and every tenth dump has
// the `pair <before> <opcode> <count>` lines of those ten (the 400 most run, after `pairs <all>`).
//
// Compiled code (`dere`) keeps two words of its own. `JIT` is the function whose machine code is
// the innermost compiled frame (or `J_HOST`: a host function it called itself), 0 when there is
// none: the VM's entries into compiled code put back what the words held. `JIT_HELP` is the
// instruction (its pc and opcode) whose helper of the VM that code called, 0 while its own
// machine code runs. The interpreter that a helper runs a callee on (one with no compiled code,
// or that left it) clears both for as long as it runs: its samples are a function's as in any
// profile. A sample with `JIT` set is counted under the two, a helper's also under
// what `CUR` says runs below it (a native, the collector): the `jit` line of a dump (the totals),
// `jf` (machine code, by function), `jh` (helpers, by opcode and what ran below) and `js` (the
// 100 call sites of helpers with the most samples). That is the split of compiled code's time
// between its own instructions and the VM's; the time inside machine code is not split further.
//
// What it does not see: compiled code (`dere`) calls JS functions and host functions itself, with
// none of the other hooks, so the per-function lines of a profile are taken with `TSUN_DERE=0`. The time is wall time: a function
// the OS took the CPU from is still charged.
//
// Every 1 s, from the host's outermost entry (`sample_tick`), the engine's thread prints what it
// gathered since the last time as `tsun prof:` lines: the totals by kind, a `name` line the first
// time a function shows, then `s <key> <self samples> <stack samples> <calls> <stacks it is the
// outermost function of>` per function.

use core::sync::atomic::Ordering::Relaxed as R;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::object::{Closure, Header, KIND_CLOSURE};
use crate::value::Value;
use crate::vm::{Proto, Vm};

pub(crate) const T_BUILTIN: u64 = 1 << 56;
pub(crate) const T_HOST: u64 = 2 << 56;
pub(crate) const T_FAST: u64 = 3 << 56;
pub(crate) const T_FN: u64 = 4 << 56;
pub(crate) const T_GC: u64 = 5 << 56;
pub(crate) const T_PROF: u64 = 6 << 56;
pub(crate) const T_PSEUDO: u64 = 7 << 56;
/// The host's entry into the VM (`Vm::enter_in`) outside a run: its context switches, `Vm::enter`.
pub(crate) const T_ENTRY: u64 = 8 << 56;
pub(crate) const T_SWITCH: u64 = 9 << 56;
/// The VM crate's `Value::call` outside the entry (tsundere-vm `profile` feature), and its `after()`.
pub const T_CALL: u64 = 10 << 56;
pub const T_AFTER: u64 = 11 << 56;
const TAG: u64 = 0xff << 56;

#[repr(align(64))]
struct Line<T>(T);

/// What runs now (see above).
static CUR: Line<AtomicU64> = Line(AtomicU64::new(0));
/// The outermost run's JS function (the host's entry into JS), 0 outside: read by the sampler with
/// `CUR`, a per-root time with no stack walk.
static ROOT: Line<AtomicU64> = Line(AtomicU64::new(0));
static ROOTS: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);
/// The outermost runs' wall time by root, timed (ns, runs): the check of the sampled split.
static mut RTIME: Option<HashMap<u64, (u64, u64)>> = None;
/// What compiled code does (see above): written by the code itself.
static JIT: Line<AtomicU64> = Line(AtomicU64::new(0));
/// The helper compiled code called: the instruction's opcode (the low byte; 255 outside an
/// instruction) and its pc above it, with bit 40 set; 0 in machine code.
static JIT_HELP: Line<AtomicU64> = Line(AtomicU64::new(0));
/// `JIT`: a host function compiled code called itself.
pub const J_HOST: u64 = 2 << 56;
/// The samples that fell in compiled code since the engine's thread last took them, by `JIT` and
/// `JIT_HELP` (a helper's with the kind of `CUR` in its top byte).
static JIT_SAMPLES: Mutex<Option<HashMap<(u64, u64), u64>>> = Mutex::new(None);

/// The words compiled code keeps (`JIT`, `JIT_HELP`).
pub fn jit_words() -> [*mut u64; 2] {
    [JIT.0.as_ptr(), JIT_HELP.0.as_ptr()]
}

/// The two words as they are, for the VM to put back after the compiled code it enters
/// (`jit_put`).
#[inline(always)]
pub(crate) fn jit_get() -> (u64, u64) {
    (JIT.0.load(R), JIT_HELP.0.load(R))
}

#[inline(always)]
pub(crate) fn jit_put(v: (u64, u64)) {
    JIT.0.store(v.0, R);
    JIT_HELP.0.store(v.1, R);
}

/// The instruction that runs (`profile-ops`): its opcode, written by its handler.
#[cfg(feature = "profile-ops")]
static OP: Line<AtomicU64> = Line(AtomicU64::new(0));
/// The instructions run since the last dump, by opcode (the engine's thread's own).
#[cfg(feature = "profile-ops")]
static mut OPS: [u64; 256] = [0; 256];
/// The samples that fell in JS code since the last dump, by the opcode that ran.
#[cfg(feature = "profile-ops")]
static OP_SAMPLES: Mutex<[u64; 256]> = Mutex::new([0; 256]);

/// The instructions run since the pairs were last printed, by the opcode before and the opcode
/// (`profile-pairs`; the engine's thread's own), and the opcode before.
#[cfg(feature = "profile-pairs")]
static mut PAIRS: [u32; 65536] = [0; 65536];
#[cfg(feature = "profile-pairs")]
static mut PREV: usize = 0;

/// The handler of opcode `op` starts.
#[cfg(feature = "profile-ops")]
#[inline(always)]
pub(crate) fn on_op(op: usize) {
    OP.0.store(op as u64, R);
    // SAFETY: the engine's thread only.
    unsafe {
        (*(&raw mut OPS))[op] += 1;
        #[cfg(feature = "profile-pairs")]
        {
            let at = (PREV << 8 | op) & 0xffff;
            let c = &mut (*(&raw mut PAIRS))[at];
            *c = c.wrapping_add(1);
            PREV = op;
        }
    }
}

/// The sampler asks for a stack: how many times since the last one (its weight).
static WANT: Line<core::sync::atomic::AtomicU32> = Line(core::sync::atomic::AtomicU32::new(0));
/// The samples since the engine's thread last took them, by `CUR`.
static SAMPLES: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);
/// A stack every this many samples in the VM.
const STACK_EVERY: u64 = 1;

// The engine's thread's own (no other thread reads them).
/// The base of the running JS frame.
static mut BASE: *mut Value = core::ptr::null_mut();
/// Per run of the interpreter in progress: `CUR` and `BASE` before it.
static mut ENTRIES: Vec<(u64, *mut Value)> = Vec::new();
/// Calls of natives: a direct-mapped table by tag, and what does not fit.
const NSLOTS: usize = 1 << 12;
static mut NCALLS: [(u64, u64); NSLOTS] = [(0, 0); NSLOTS];
static mut NMORE: Option<HashMap<u64, u64>> = None;

struct State {
    incl: HashMap<u64, u64>,
    roots: HashMap<u64, u64>,
    /// A native's samples by its JS caller (the frame that called it).
    callers: HashMap<(u64, u64), u64>,
    stacks: u64,
    walk: Vec<u64>,
    named: HashSet<u64>,
    last: Option<Instant>,
    start: Option<Instant>,
    seq: u32,
}

static mut STATE: Option<State> = None;

fn state() -> &'static mut State {
    // SAFETY: the engine's thread only.
    unsafe {
        (*(&raw mut STATE)).get_or_insert_with(|| State {
            incl: HashMap::new(),
            roots: HashMap::new(),
            callers: HashMap::new(),
            stacks: 0,
            walk: Vec::new(),
            named: HashSet::new(),
            last: None,
            start: None,
            seq: 0,
        })
    }
}

#[inline(always)]
fn key_of(p: *const Proto) -> u64 {
    if p.is_null() { T_PSEUDO } else { p as u64 }
}

/// The frame at `base` is entered (its callee slot and links written), a closure of `p`.
#[inline(always)]
pub(crate) unsafe fn on_call(vm: *mut Vm, base: *mut Value, p: *const Proto) {
    unsafe {
        let c = &(*p).prof_calls;
        c.store(c.load(R) + 1, R);
        CUR.0.store(p as u64, R);
        BASE = base;
        if WANT.0.load(R) != 0 {
            stack(vm, base, 0);
        }
    }
}

/// The frame at `base` is about to return (still whole).
#[inline(always)]
pub(crate) unsafe fn on_leave(vm: *mut Vm, base: *mut Value) {
    if WANT.0.load(R) != 0 {
        unsafe { stack(vm, base, 0) };
    }
}

/// The frame at `base` runs again (after a return, or as the unwinder's next frame).
#[inline(always)]
pub(crate) unsafe fn on_resume(base: *mut Value) {
    unsafe {
        let p = (*(*base.sub(3)).ptr::<Closure>()).proto;
        CUR.0.store(key_of(p), R);
        BASE = base;
    }
}

/// A run of the interpreter on the frame at `base` (a pseudo-frame of the host's, or a resumed
/// generator's).
#[inline(always)]
pub(crate) unsafe fn run<T>(base: *mut Value, f: impl FnOnce() -> T) -> T {
    unsafe {
        let entries = &mut *(&raw mut ENTRIES);
        let outer = entries.is_empty();
        entries.push((CUR.0.load(R), BASE));
        let c = *base.sub(3);
        let k = if c.is_object() && (*c.ptr::<Header>()).kind == KIND_CLOSURE { key_of((*c.ptr::<Closure>()).proto) } else { T_PSEUDO };
        if outer {
            // A pseudo-frame's callee is its window's first register; a generator's frame is its own.
            let callee = *base;
            let root = if k != T_PSEUDO { k } else if callee.is_object() && (*callee.ptr::<Header>()).kind == KIND_CLOSURE { key_of((*callee.ptr::<Closure>()).proto) } else { T_PSEUDO };
            ROOT.0.store(root, R);
        }
        let t0 = if outer { Some((Instant::now(), ROOT.0.load(R))) } else { None };
        CUR.0.store(k, R);
        BASE = base;
        let r = f();
        if let Some((t0, root)) = t0 {
            let e = (*(&raw mut RTIME)).get_or_insert_with(HashMap::new).entry(root).or_default();
            e.0 += t0.elapsed().as_nanos() as u64;
            e.1 += 1;
        }
        let (cur, b) = (*(&raw mut ENTRIES)).pop().unwrap_or((0, core::ptr::null_mut()));
        CUR.0.store(cur, R);
        BASE = b;
        if outer {
            ROOT.0.store(0, R);
        }
        r
    }
}

/// The interpreter on the frame at `base` for compiled code (a callee with no code of its own, or
/// one that left it): no compiled code is the innermost frame while it runs, so its samples are
/// the interpreter's (the running function's), not the helper's that started it.
#[inline(always)]
pub(crate) unsafe fn nested<T>(base: *mut Value, f: impl FnOnce() -> T) -> T {
    unsafe {
        let j = jit_get();
        let (cur, b) = (CUR.0.load(R), BASE);
        jit_put((0, 0));
        on_resume(base);
        let r = f();
        CUR.0.store(cur, R);
        BASE = b;
        jit_put(j);
        r
    }
}

/// A native starts (its tag): what ran before, for `native_end`.
#[inline(always)]
pub(crate) unsafe fn native_begin(tag: u64) -> u64 {
    unsafe {
        let i = (tag.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 52) as usize;
        let slot = &mut (*(&raw mut NCALLS))[i];
        if slot.0 == tag {
            slot.1 += 1;
        } else {
            count_more(i, tag);
        }
        let saved = CUR.0.load(R);
        CUR.0.store(tag, R);
        saved
    }
}

/// A native's first call in its slot (or any call of one whose slot another holds): its name is
/// taken now, while the object is alive (a native made for one call, a promise's resolver, is
/// gone by the time of the dump).
#[cold]
#[inline(never)]
unsafe fn count_more(i: usize, tag: u64) {
    unsafe {
        let names = (*(&raw mut NNAMES)).get_or_insert_with(HashMap::new);
        if !names.contains_key(&tag) {
            names.insert(tag, native_name(tag));
        }
        let slot = &mut (*(&raw mut NCALLS))[i];
        if slot.0 == 0 {
            *slot = (tag, 1);
        } else {
            *(*(&raw mut NMORE)).get_or_insert_with(HashMap::new).entry(tag).or_default() += 1;
        }
    }
}

/// The natives' names, taken at their first call.
static mut NNAMES: Option<HashMap<u64, String>> = None;

#[inline(always)]
pub(crate) unsafe fn native_end(vm: *mut Vm, tag: u64, saved: u64) {
    unsafe {
        if WANT.0.load(R) != 0 {
            stack(vm, BASE, tag);
        }
        CUR.0.store(saved, R);
    }
}

/// Sets what runs; what ran before.
#[inline(always)]
pub fn set(tag: u64) -> u64 {
    let saved = CUR.0.load(R);
    CUR.0.store(tag, R);
    saved
}

/// Runs `f` as `tag` (the collector), not counted as a call.
#[inline(always)]
pub(crate) fn tagged<T>(tag: u64, f: impl FnOnce() -> T) -> T {
    let saved = CUR.0.load(R);
    CUR.0.store(tag, R);
    let r = f();
    CUR.0.store(saved, R);
    r
}

/// The stack from the frame at `base` (and `leaf`, a native, when not 0): each function on it
/// counted once.
#[cold]
#[inline(never)]
unsafe fn stack(vm: *mut Vm, mut base: *mut Value, leaf: u64) {
    unsafe {
        let w = WANT.0.swap(0, R) as u64;
        let saved = CUR.0.load(R);
        CUR.0.store(T_PROF, R);
        let st = state();
        let mut walk = core::mem::take(&mut st.walk);
        walk.clear();
        if leaf != 0 {
            walk.push(leaf);
        }
        let (lo, hi) = (*vm).stack_lo();
        let entries = &*(&raw const ENTRIES);
        let mut e = entries.len();
        let mut depth = 0;
        while depth < 512 {
            depth += 1;
            let at = base as usize;
            if base.is_null() || at < lo + 24 || at >= hi || at % 8 != 0 {
                break;
            }
            let c = *base.sub(3);
            if !c.is_object() || (*c.ptr::<Header>()).kind != KIND_CLOSURE {
                break;
            }
            let p = (*c.ptr::<Closure>()).proto;
            if p.is_null() {
                // A pseudo-frame: the run a native (or the host) started; on below it.
                if e == 0 {
                    break;
                }
                e -= 1;
                let (cur, b) = entries[e];
                if matches!(cur & TAG, T_BUILTIN | T_HOST | T_FAST | T_FN) {
                    walk.push(cur);
                }
                base = b;
                continue;
            }
            walk.push(p as u64);
            base = (*base.sub(1)).0 as *mut Value;
        }
        if leaf != 0 && let Some(&caller) = walk.get(1) {
            *st.callers.entry((leaf, caller)).or_default() += w;
        }
        // The outermost function (the host's entry into JS): the last one pushed.
        if let Some(&root) = walk.last() {
            *st.roots.entry(root).or_default() += w;
        }
        walk.sort_unstable();
        walk.dedup();
        for &k in &walk {
            *st.incl.entry(k).or_default() += w;
        }
        st.stacks += w;
        st.walk = walk;
        CUR.0.store(saved, R);
    }
}

/// The sampler: bursts of `BURST` (a sample every `period_ns`, 25 µs) longer than several frames,
/// spun with a yield between reads (another thread that wants the CPU gets it at once), then a
/// random 60..120 ms of sleep. Measured on the way here: a thread that spun all the time took the
/// host from 155 fps to 40 with frames of seconds (the engine's job system has a worker per logical
/// CPU and waits for all of them); a sample after each 0.5 ms timer tick, then a whole tick sampled
/// after each wake, were both tied to the frame (the host's loop sleeps ~1.5 ms a frame and wakes on
/// the same ticks, and the OS wakes the two together): the early phase read 40, then 234 µs a frame
/// for a run timed at 130. A burst that holds five frames starts wherever it likes.
const BURST: Duration = Duration::from_millis(30);

fn sampler(period_ns: u64) {
    let mut x: u64 = 0x2545_F491_4F6C_DD1D;
    let mut flushed = Instant::now();
    let mut local: HashMap<u64, u64> = HashMap::new();
    let mut local_roots: HashMap<u64, u64> = HashMap::new();
    let mut local_jit: HashMap<(u64, u64), u64> = HashMap::new();
    let mut in_vm = 0u64;
    #[cfg(feature = "profile-ops")]
    let mut local_ops = [0u64; 256];
    let mut t = Instant::now();
    let mut next = t;
    loop {
        let mut now = Instant::now();
        if now.duration_since(t) >= BURST {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            std::thread::sleep(Duration::from_millis(60 + x % 61));
            t = Instant::now();
            next = t;
            now = t;
        }
        while now < next {
            std::thread::yield_now();
            now = Instant::now();
        }
        next += Duration::from_nanos(period_ns);
        let v = CUR.0.load(R);
        *local.entry(v).or_default() += 1;
        // Compiled code: its own instructions, or a helper (with what runs below it).
        let j = JIT.0.load(R);
        if j != 0 {
            let h = if j & TAG == 0 { JIT_HELP.0.load(R) } else { 0 };
            let h = if h != 0 { h | v & TAG } else { 0 };
            *local_jit.entry((j, h)).or_default() += 1;
        }
        if v != 0 {
            *local_roots.entry(ROOT.0.load(R)).or_default() += 1;
        }
        // JS code ran: by the instruction (a JS function's key has no tag).
        #[cfg(feature = "profile-ops")]
        if v != 0 && v & TAG == 0 {
            local_ops[OP.0.load(R) as usize & 255] += 1;
        }
        if v != 0 {
            in_vm += 1;
            if in_vm % STACK_EVERY == 0 {
                WANT.0.fetch_add(1, R);
            }
        }
        if now.duration_since(flushed) >= Duration::from_millis(20) {
            let mut g = SAMPLES.lock().unwrap();
            let m = g.get_or_insert_with(HashMap::new);
            for (k, n) in local.drain() {
                *m.entry(k).or_default() += n;
            }
            drop(g);
            if !local_jit.is_empty() {
                let mut g = JIT_SAMPLES.lock().unwrap();
                let m = g.get_or_insert_with(HashMap::new);
                for (k, n) in local_jit.drain() {
                    *m.entry(k).or_default() += n;
                }
            }
            let mut g = ROOTS.lock().unwrap();
            let m = g.get_or_insert_with(HashMap::new);
            for (k, n) in local_roots.drain() {
                *m.entry(k).or_default() += n;
            }
            #[cfg(feature = "profile-ops")]
            {
                drop(g);
                let mut g = OP_SAMPLES.lock().unwrap();
                for (to, n) in g.iter_mut().zip(local_ops.iter_mut()) {
                    *to += core::mem::take(n);
                }
            }
            flushed = now;
        }
    }
}

fn kind_name(k: u64) -> &'static str {
    match k & TAG {
        0 => "js",
        T_BUILTIN => "builtin",
        T_HOST => "host",
        T_FAST => "fast",
        T_FN => "native",
        T_GC => "gc",
        T_PROF => "prof",
        T_PSEUDO => "pseudo",
        T_ENTRY => "entry",
        T_SWITCH => "switch",
        T_CALL => "call",
        T_AFTER => "after",
        _ => "?",
    }
}

/// A native's name (its tag holds the object, or the function's address).
unsafe fn native_name(k: u64) -> String {
    unsafe {
        let ptr = k & !TAG;
        match k & TAG {
            T_BUILTIN | T_HOST | T_FAST => {
                let n = ptr as *const crate::object::Native;
                format!("{}\t@{ptr:x}", crate::rt::atom_name((*n).name))
            }
            T_FN => format!("native@{ptr:x}\t-"),
            _ => format!("{}\t-", kind_name(k)),
        }
    }
}

fn proto_name(p: &Proto) -> String {
    let name = p.real_name.as_deref().unwrap_or(&p.name);
    let name = if name.is_empty() { "<anon>" } else { name };
    let at = match (p.sources.as_ref(), p.positions.first()) {
        (Some(s), Some(pos)) => match s.get(pos.source as usize) {
            Some(src) => format!("{}:{}:{}", src.name, pos.line, pos.col),
            None => "?".into(),
        },
        _ => "-".into(),
    };
    format!("{name}#{}\t{at}", p.index)
}

/// From the host's outermost entry: starts the sampler, and every 1 s prints what was gathered.
pub(crate) fn sample_tick(vm: &Vm) {
    use std::sync::OnceLock;
    static PERIOD: OnceLock<u64> = OnceLock::new();
    let period = *PERIOD.get_or_init(|| {
        let us: f64 = std::env::var("TSUN_SAMPLE").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
        if us > 0.0 {
            let ns = (us * 1000.0) as u64;
            std::thread::Builder::new().name("tsun-sampler".into()).spawn(move || sampler(ns)).ok();
            eprintln!("tsun prof: sampling: bursts of 30 ms, a sample every {us} us, then 60..120 ms of sleep; a stack asked at every sample in the VM");
        }
        (us * 1000.0) as u64
    });
    if period == 0 {
        return;
    }
    let st = state();
    let now = Instant::now();
    let Some(last) = st.last else {
        st.last = Some(now);
        st.start = Some(now);
        return;
    };
    if now.duration_since(last) < Duration::from_secs(1) {
        return;
    }
    st.last = Some(now);
    tagged(T_PROF, || unsafe { dump(vm, st, now.duration_since(last).as_secs_f64(), now.duration_since(st.start.unwrap()).as_secs_f64()) });
}

unsafe fn dump(vm: &Vm, st: &mut State, dt: f64, t: f64) {
    unsafe {
        let samples = SAMPLES.lock().unwrap().take().unwrap_or_default();
        let root_samples = ROOTS.lock().unwrap().take().unwrap_or_default();
        let jit = JIT_SAMPLES.lock().unwrap().take().unwrap_or_default();
        let jit_fns: HashSet<u64> = jit.keys().map(|k| k.0).collect();
        let incl = core::mem::take(&mut st.incl);
        let roots = core::mem::take(&mut st.roots);
        let callers = core::mem::take(&mut st.callers);
        let stacks = core::mem::take(&mut st.stacks);
        let mut calls: HashMap<u64, u64> = HashMap::new();
        for slot in (*(&raw mut NCALLS)).iter_mut() {
            if slot.0 != 0 && slot.1 != 0 {
                calls.insert(slot.0, slot.1);
                slot.1 = 0;
            }
        }
        if let Some(m) = (*(&raw mut NMORE)).as_mut() {
            for (k, n) in m.drain() {
                *calls.entry(k).or_default() += n;
            }
        }
        let mut names: Vec<(u64, String)> = Vec::new();
        vm.each_proto(|p| {
            let k = p as *const Proto as u64;
            let n = p.prof_calls.swap(0, R);
            if n > 0 {
                calls.insert(k, n);
            }
            if (n > 0 || samples.contains_key(&k) || incl.contains_key(&k) || root_samples.contains_key(&k) || jit_fns.contains(&k)) && st.named.insert(k) {
                names.push((k, proto_name(p)));
            }
        });
        let mut by = [0u64; 13];
        let mut total = 0u64;
        for (&k, &n) in &samples {
            total += n;
            let i = if k == 0 { 0 } else { match k & TAG { 0 => 1, T_BUILTIN => 2, T_HOST => 3, T_FAST => 4, T_FN => 5, T_GC => 6, T_PROF => 7, T_ENTRY => 9, T_SWITCH => 10, T_CALL => 11, T_AFTER => 12, _ => 8 } };
            by[i] += n;
        }
        let mut out = String::new();
        use core::fmt::Write;
        st.seq += 1;
        let _ = writeln!(out, "tsun prof: dump {} t {t:.3} dt {dt:.3} samples {total} stacks {stacks}", st.seq);
        let _ = writeln!(
            out,
            "tsun prof: kinds outside {} js {} builtin {} host {} fast {} native {} gc {} prof {} pseudo {} entry {} switch {} call {} after {}",
            by[0], by[1], by[2], by[3], by[4], by[5], by[6], by[7], by[8], by[9], by[10], by[11], by[12]
        );
        for (k, n) in names {
            let _ = writeln!(out, "tsun prof: name {k:x} js {n}");
        }
        let mut keys: HashSet<u64> = samples.keys().copied().collect();
        keys.extend(incl.keys().copied());
        keys.extend(calls.keys().copied());
        keys.remove(&0);
        let nnames = (*(&raw const NNAMES)).as_ref();
        for &k in &keys {
            if k & TAG != 0 && st.named.insert(k) {
                // A native's name as its first call saw it; the others (the collector, ...) by kind.
                let name = match nnames.and_then(|m| m.get(&k)) {
                    Some(n) => n.clone(),
                    None if matches!(k & TAG, T_FN | T_GC | T_PROF | T_PSEUDO | T_ENTRY | T_SWITCH | T_CALL | T_AFTER) => native_name(k),
                    None => format!("?\t@{:x}", k & !TAG),
                };
                let _ = writeln!(out, "tsun prof: name {k:x} {} {}", kind_name(k), name);
            }
        }
        for k in keys {
            let _ = writeln!(
                out,
                "tsun prof: s {k:x} {} {} {} {}",
                samples.get(&k).copied().unwrap_or(0),
                incl.get(&k).copied().unwrap_or(0),
                calls.get(&k).copied().unwrap_or(0),
                roots.get(&k).copied().unwrap_or(0)
            );
        }
        for (k, n) in &root_samples {
            let _ = writeln!(out, "tsun prof: r {k:x} {n}");
        }
        if let Some(m) = (*(&raw mut RTIME)).as_mut() {
            for (k, (ns, n)) in m.drain() {
                let _ = writeln!(out, "tsun prof: rt {k:x} {ns} {n}");
            }
        }
        #[cfg(feature = "profile-ops")]
        {
            let taken = core::mem::replace(&mut *OP_SAMPLES.lock().unwrap(), [0; 256]);
            let ops = &mut *(&raw mut OPS);
            for (op, name) in crate::interp::OP_NAMES.iter().enumerate() {
                if taken[op] != 0 || ops[op] != 0 {
                    let _ = writeln!(out, "tsun prof: op {name} {} {}", taken[op], ops[op]);
                }
                ops[op] = 0;
            }
        }
        // Every tenth dump: the pairs of those ten, the 400 most run.
        #[cfg(feature = "profile-pairs")]
        if st.seq % 10 == 0 {
            let pairs = &mut *(&raw mut PAIRS);
            let mut all: Vec<(u32, usize)> = pairs.iter().enumerate().filter(|(_, n)| **n != 0).map(|(i, n)| (*n, i)).collect();
            all.sort_unstable_by(|a, b| b.cmp(a));
            let total: u64 = all.iter().map(|x| x.0 as u64).sum();
            let _ = writeln!(out, "tsun prof: pairs {total}");
            let names = crate::interp::OP_NAMES;
            for (n, i) in all.into_iter().take(400) {
                let (a, b) = (i >> 8, i & 255);
                if a < names.len() && b < names.len() {
                    let _ = writeln!(out, "tsun prof: pair {} {} {n}", names[a], names[b]);
                }
            }
            pairs.fill(0);
        }
        // Compiled code: the samples in machine code, in the VM's helpers and in host functions
        // it called; then by function (`jf`) and by the helper's instruction and what ran below
        // it (`jh`).
        if !jit.is_empty() {
            let (mut code, mut help, mut host) = (0u64, 0u64, 0u64);
            let mut fns: HashMap<u64, u64> = HashMap::new();
            let mut ops: HashMap<(usize, u64), u64> = HashMap::new();
            let mut sites: Vec<(u64, u64, u64)> = Vec::new();
            for (&(f, h), &n) in &jit {
                if f & TAG != 0 {
                    host += n;
                } else if h == 0 {
                    code += n;
                    *fns.entry(f).or_default() += n;
                } else {
                    help += n;
                    *ops.entry(((h & 255) as usize, h & TAG)).or_default() += n;
                    sites.push((n, f, h));
                }
            }
            let below = |t: u64| if t == 0 { "vm" } else { kind_name(t) };
            let op_name = |op: usize| crate::interp::OP_NAMES.get(op).copied().unwrap_or("-");
            let _ = writeln!(out, "tsun prof: jit code {code} help {help} host {host}");
            for (k, n) in fns {
                let _ = writeln!(out, "tsun prof: jf {k:x} {n}");
            }
            for ((op, t), n) in ops {
                let _ = writeln!(out, "tsun prof: jh {} {} {n}", op_name(op), below(t));
            }
            sites.sort_unstable_by(|a, b| b.cmp(a));
            for (n, f, h) in sites.into_iter().take(100) {
                let _ = writeln!(out, "tsun prof: js {f:x} {} {} {} {n}", (h >> 8) & 0xffff_ffff, op_name((h & 255) as usize), below(h & TAG));
            }
        }
        for ((leaf, caller), n) in callers {
            let _ = writeln!(out, "tsun prof: c {leaf:x} {caller:x} {n}");
        }
        eprint!("{out}");
    }
}
