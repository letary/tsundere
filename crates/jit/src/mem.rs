//! The memory compiled code lives in: one run of pages after another, each function right after
//! the one before it.
//!
//! `cranelift-jit`'s own provider closes its current mapping whenever the module's definitions
//! are finalised, which this crate does after each function (a function runs as soon as it is
//! compiled): so every function got a mapping of its own, at the system's allocation boundary
//! (64 KB on Windows, a page elsewhere). Functions that all start at the same offset of such a
//! boundary share the sets of every cache level and take a TLB entry each: 500 small functions
//! called in turn ran several times slower than interpreted, an empty one 36 ns a call against 12
//! (docs/jit.md, "Code size"). Here a function starts at the next aligned byte after the last one
//! (`log2_min_function_alignment`: 64 bytes), in chunks of [`CODE_CHUNK`].
//!
//! A page that takes new code is writable and executable until the function is finalised, then
//! executable only: the functions already on it keep running while the next one is written (a
//! compile can start from a call compiled code makes: `interp::jit::direct`). The few bytes of
//! data Cranelift asks for (constant pools go in the code; this is for objects of the module,
//! which this crate does not define) stay writable in chunks of their own.
//!
//! macOS has a pool of its own ([`apple`]): a process signed with the hardened runtime may only
//! execute pages mapped with `MAP_JIT`. On Apple silicon their writability is a switch of the
//! thread, not a protection of the pages; on Intel they stay writable and executable.

use cranelift_jit::{BranchProtection, JITMemoryKind, JITMemoryProvider};
use cranelift_module::{ModuleError, ModuleResult};
use region::{Allocation, Protection};
use std::io;

/// A chunk of code: about 400 functions of the size a game's functions compile to.
const CODE_CHUNK: usize = 2 << 20;
const DATA_CHUNK: usize = 64 << 10;

fn align_up(n: usize, align: usize) -> usize {
    n.div_ceil(align) * align
}

#[cfg(not(target_os = "macos"))]
type Code = Pool;
#[cfg(target_os = "macos")]
type Code = apple::Pool;

/// Whether [`Packed`] serves this processor and system: elsewhere new code needs the instruction
/// cache cleared, which the library's own provider does.
pub(crate) const PACKED: bool = cfg!(any(target_arch = "x86_64", target_arch = "x86", all(target_os = "macos", target_arch = "aarch64")));

/// Chunks filled from their start, the last one the current one.
#[cfg_attr(target_os = "macos", allow(dead_code))]
struct Pool {
    chunks: Vec<Allocation>,
    /// The first free byte of the current chunk.
    at: usize,
    chunk: usize,
    /// The pages of the current chunk that are writable and executable now: bytes from, to.
    open: Option<(usize, usize)>,
    code: bool,
}

impl Pool {
    fn new(code: bool) -> Pool {
        Pool { chunks: Vec::new(), at: 0, chunk: if code { CODE_CHUNK } else { DATA_CHUNK }, open: None, code }
    }

    fn base(&self) -> *mut u8 {
        self.chunks.last().map_or(core::ptr::null_mut(), |c| c.as_ptr::<u8>() as *mut u8)
    }

    /// The open pages made executable only.
    fn close(&mut self) -> Result<(), region::Error> {
        if let Some((from, to)) = self.open.take() {
            unsafe { region::protect(self.base().add(from), to - from, Protection::READ_EXECUTE)? };
        }
        Ok(())
    }

    fn allocate(&mut self, size: usize, align: usize) -> Result<*mut u8, region::Error> {
        let align = align.max(1);
        let mut at = align_up(self.at, align);
        if self.chunks.last().is_none_or(|c| at + size > c.len()) {
            self.close()?;
            // A chunk starts on a page, which every alignment asked for divides.
            self.chunks.push(region::alloc(self.chunk.max(size), Protection::READ_WRITE)?);
            at = 0;
        }
        if self.code {
            let page = region::page::size();
            let (from, to) = (at / page * page, align_up(at + size, page));
            let (lo, hi) = self.open.map_or((from, to), |(a, b)| (a.min(from), b.max(to)));
            unsafe { region::protect(self.base().add(from), to - from, Protection::READ_WRITE_EXECUTE)? };
            self.open = Some((lo, hi));
        }
        self.at = at + size;
        Ok(unsafe { self.base().add(at) })
    }
}

/// The provider `JITBuilder::memory_provider` takes.
pub(crate) struct Packed {
    code: Code,
    data: Pool,
}

// SAFETY: the mappings are this value's alone; the JIT is used from one thread at a time.
unsafe impl Send for Packed {}

impl Packed {
    /// An error: this process may not have executable memory, and everything stays interpreted.
    pub(crate) fn new() -> Result<Packed, String> {
        #[cfg(target_os = "macos")]
        apple::available()?;
        Ok(Packed { code: Code::new(true), data: Pool::new(false) })
    }
}

impl JITMemoryProvider for Packed {
    fn allocate(&mut self, size: usize, align: u64, kind: JITMemoryKind) -> io::Result<*mut u8> {
        match kind {
            JITMemoryKind::Executable => self.code.allocate(size, align as usize).map_err(io::Error::other),
            JITMemoryKind::Writable | JITMemoryKind::ReadOnly => self.data.allocate(size, align as usize).map_err(io::Error::other),
        }
    }

    unsafe fn free_memory(&mut self) {
        self.code = Code::new(true);
        self.data = Pool::new(false);
    }

    fn finalize(&mut self, _: BranchProtection) -> ModuleResult<()> {
        self.code.close().map_err(|e| ModuleError::Backend(anyhow::Error::new(e).context("compiled code made executable")))
    }
}

/// Compiled code can run on this thread again, whatever became of the compile under way: for the
/// paths that give a function up between `define_function` and `finalize_definitions`.
pub(crate) fn seal() {
    #[cfg(target_os = "macos")]
    apple::writable(false);
}

/// macOS. The whole process has one `MAP_JIT` mapping (Apple documents one as the most a hardened
/// process with the `allow-jit` entitlement may make), reserved at the first compile and committed
/// page by page as it is written; every thread's pool takes chunks of it. A page of any other
/// mapping made executable is refused under the hardened runtime: on Apple silicon the process is
/// killed at its first call, on Intel `mprotect` fails and nothing gets compiled. Without the
/// entitlement the mapping itself is refused, and the JIT is off before its first compile.
///
/// On Apple silicon the pages are writable or executable per thread: the compiling thread switches
/// to writing when Cranelift asks for a function's memory and back when the function is finalised,
/// and runs no compiled code in between. Other threads keep running theirs. On Intel they are both
/// at once, and the instruction cache follows what is written.
#[cfg(target_os = "macos")]
mod apple {
    use super::align_up;
    use std::sync::{Mutex, OnceLock};

    /// What a direct branch reaches either way, so any function can call any other.
    const REGION: usize = 128 << 20;
    /// A thread's share at a time: about 200 functions.
    const CHUNK: usize = 1 << 20;

    #[cfg(target_arch = "aarch64")]
    unsafe extern "C" {
        fn pthread_jit_write_protect_np(enabled: std::ffi::c_int);
        fn sys_icache_invalidate(start: *mut std::ffi::c_void, len: usize);
    }

    struct Region {
        /// The mapping's start; it is never unmapped.
        base: *mut u8,
        /// The chunks no pool holds, by index, the lowest last.
        free: Mutex<Vec<usize>>,
    }

    // SAFETY: the mapping is only handed out in chunks, each to one pool, under the lock.
    unsafe impl Send for Region {}
    unsafe impl Sync for Region {}

    fn region() -> Result<&'static Region, String> {
        static REGION_: OnceLock<Result<Region, String>> = OnceLock::new();
        REGION_
            .get_or_init(|| {
                // `MAP_JIT` asked for here: `region` adds it on Apple silicon only.
                let prot = libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC;
                let flags = libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_JIT;
                let map = unsafe { libc::mmap(core::ptr::null_mut(), REGION, prot, flags, -1, 0) };
                if map == libc::MAP_FAILED {
                    return Err(format!("no executable memory (a MAP_JIT mapping: {})", std::io::Error::last_os_error()));
                }
                Ok(Region { base: map.cast(), free: Mutex::new((0..REGION / CHUNK).rev().collect()) })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    pub(super) fn available() -> Result<(), String> {
        region().map(|_| ())
    }

    /// This thread writes the region's pages (and can run none of them), or runs them. Intel has
    /// no such switch.
    pub(super) fn writable(on: bool) {
        #[cfg(target_arch = "aarch64")]
        unsafe {
            pthread_jit_write_protect_np(std::ffi::c_int::from(!on))
        };
        #[cfg(not(target_arch = "aarch64"))]
        let _ = on;
    }

    pub(super) struct Pool {
        /// The last one is the current one.
        chunks: Vec<usize>,
        at: usize,
        /// What was handed out since the last `close`: address, size.
        fresh: Vec<(*mut u8, usize)>,
    }

    impl Pool {
        pub(super) fn new(_code: bool) -> Pool {
            Pool { chunks: Vec::new(), at: 0, fresh: Vec::new() }
        }

        pub(super) fn allocate(&mut self, size: usize, align: usize) -> Result<*mut u8, String> {
            let region = region()?;
            let mut at = align_up(self.at, align.max(1));
            if self.chunks.is_empty() || at + size > CHUNK {
                if size > CHUNK {
                    return Err(format!("a function of {size} bytes"));
                }
                let chunk = region.free.lock().unwrap().pop().ok_or("the process's executable memory is used up")?;
                self.chunks.push(chunk);
                at = 0;
            }
            self.at = at + size;
            let chunk = self.chunks[self.chunks.len() - 1];
            let ptr = unsafe { region.base.add(chunk * CHUNK + at) };
            self.fresh.push((ptr, size));
            writable(true);
            Ok(ptr)
        }

        pub(super) fn close(&mut self) -> Result<(), region::Error> {
            writable(false);
            #[cfg(target_arch = "aarch64")]
            for (ptr, size) in self.fresh.drain(..) {
                unsafe { sys_icache_invalidate(ptr.cast(), size) };
            }
            #[cfg(not(target_arch = "aarch64"))]
            self.fresh.clear();
            Ok(())
        }
    }

    impl Drop for Pool {
        fn drop(&mut self) {
            writable(false);
            if let Ok(region) = region() {
                region.free.lock().unwrap().append(&mut self.chunks);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::Pool;

        /// A function returning `n`, written and run while the other threads write and run theirs,
        /// past the end of a chunk; the chunks come back.
        #[test]
        fn threads_write_and_run_code_at_once() {
            let threads: Vec<_> = (0..8u32)
                .map(|t| {
                    std::thread::spawn(move || {
                        let mut pool = Pool::new(true);
                        let mut made: Vec<(extern "C" fn() -> u32, u32)> = Vec::new();
                        for i in 0..600u32 {
                            let n = (t * 600 + i) & 0xffff;
                            let at = pool.allocate(4096, 64).unwrap();
                            // `mov w0, #n; ret`
                            #[cfg(target_arch = "aarch64")]
                            unsafe {
                                let at = at as *mut u32;
                                at.write(0x5280_0000 | n << 5);
                                at.add(1).write(0xd65f_03c0);
                            }
                            // `mov eax, n; ret`
                            #[cfg(target_arch = "x86_64")]
                            unsafe {
                                at.write(0xb8);
                                (at.add(1) as *mut u32).write_unaligned(n);
                                at.add(5).write(0xc3);
                            }
                            pool.close().unwrap();
                            made.push((unsafe { core::mem::transmute::<*mut u8, extern "C" fn() -> u32>(at) }, n));
                            assert_eq!(made[i as usize / 2].0(), made[i as usize / 2].1);
                        }
                        assert!(pool.chunks.len() > 1);
                        assert!(made.iter().all(|(f, n)| f() == *n));
                    })
                })
                .collect();
            threads.into_iter().for_each(|t| t.join().unwrap());
            assert_eq!(super::region().unwrap().free.lock().unwrap().len(), super::REGION / super::CHUNK);
            assert!(Pool::new(true).allocate(super::CHUNK + 1, 64).is_err());
        }
    }
}
