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

/// Chunks filled from their start, the last one the current one.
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
    code: Pool,
    data: Pool,
}

// SAFETY: the mappings are this value's alone; the JIT is used from one thread at a time.
unsafe impl Send for Packed {}

impl Packed {
    pub(crate) fn new() -> Packed {
        Packed { code: Pool::new(true), data: Pool::new(false) }
    }
}

impl JITMemoryProvider for Packed {
    fn allocate(&mut self, size: usize, align: u64, kind: JITMemoryKind) -> io::Result<*mut u8> {
        let pool = match kind {
            JITMemoryKind::Executable => &mut self.code,
            JITMemoryKind::Writable | JITMemoryKind::ReadOnly => &mut self.data,
        };
        pool.allocate(size, align as usize).map_err(io::Error::other)
    }

    unsafe fn free_memory(&mut self) {
        self.code = Pool::new(true);
        self.data = Pool::new(false);
    }

    fn finalize(&mut self, _: BranchProtection) -> ModuleResult<()> {
        self.code.close().map_err(|e| ModuleError::Backend(anyhow::Error::new(e).context("compiled code made executable")))
    }
}
