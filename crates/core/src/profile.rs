//! Counts of calls, for measuring what share of a host's frame they are (feature `profile`, off
//! in every shipped build). With `TSUN_CALLS_LOG` set, a line goes to stderr about once a second,
//! from where the host enters the VM:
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
