//! Process-wide runtime state: the allocator, the atoms, the roots of the shapes (`shape.rs`).
//!
//! One VM at a time in the prototype, so this is a plain static: `decref` reaches the allocator
//! without carrying a VM pointer. Making it per-VM later means finding the heap from the object
//! (an aligned chunk header), not threading a pointer through every release.
//!
//! The state is not thread-safe, so a process-wide reentrant lock guards it (`lock`): a VM holds
//! it for its whole life (and only one VM exists at a time: `Vm::new`), and every safe entry point
//! that touches the state from outside a VM takes it for its call (the compiler's `build`
//! functions, the disassembler, dropping a module). Inside a VM nothing locks again: the VM's
//! guard covers its thread and keeps every other thread out.
//!
//! The lock is the runtime's own, not `std`'s `ReentrantLock`, for one thing that one cannot do:
//! be handed to another thread while it is held (`hand_over`), which is how a VM continues on
//! another thread (`Vm::adopt_thread`). Its owner is a number per thread (`this_thread`), its
//! count the owner's alone; a thread that does not own it waits on a condition variable until no
//! thread does.

use crate::object::{Header, KIND_FREE, decref, incref};
use crate::value::Value;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::collections::HashMap;
use std::sync::{Condvar, Mutex};

/// The thread that holds the runtime (`this_thread`), 0 while none does.
static OWNER: AtomicU64 = AtomicU64::new(0);
/// How many guards the owner holds. Only the owner reads or writes it.
static COUNT: AtomicUsize = AtomicUsize::new(0);
/// What a thread that waits for the runtime sleeps on: taken to change `OWNER` from 0 or to 0.
static GATE: Mutex<()> = Mutex::new(());
static FREED: Condvar = Condvar::new();

/// The number of the calling thread: given on its first call, never 0, never reused in the
/// process. Readable at any time of the thread's life, its end included (a constant-initialized
/// thread local without a destructor).
pub fn this_thread() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    thread_local! {
        static ME: core::cell::Cell<u64> = const { core::cell::Cell::new(0) };
    }
    ME.with(|me| {
        if me.get() == 0 {
            me.set(NEXT.fetch_add(1, Ordering::Relaxed));
        }
        me.get()
    })
}

/// Whether the calling thread holds the runtime: the thread a live VM runs on (or one compiling
/// while no VM lives).
pub fn owns_runtime() -> bool {
    OWNER.load(Ordering::Acquire) == this_thread()
}

/// Exclusive use of the runtime state by this thread until the guard drops (`lock`). Not `Send`:
/// it is dropped where it was taken, or, for the VM's, by the thread the VM was handed to.
pub struct RuntimeGuard {
    _not_send: core::marker::PhantomData<*const ()>,
}

impl Drop for RuntimeGuard {
    fn drop(&mut self) {
        if COUNT.fetch_sub(1, Ordering::Relaxed) == 1 {
            let _gate = GATE.lock().unwrap_or_else(|e| e.into_inner());
            OWNER.store(0, Ordering::Release);
            FREED.notify_all();
        }
    }
}

/// Exclusive use of the runtime state by this thread until the guard drops; a thread that holds
/// it already takes it again at once, any other waits until no thread holds it.
pub(crate) fn lock() -> RuntimeGuard {
    let me = this_thread();
    if OWNER.load(Ordering::Acquire) != me {
        let mut gate = GATE.lock().unwrap_or_else(|e| e.into_inner());
        while OWNER.compare_exchange(0, me, Ordering::Acquire, Ordering::Relaxed).is_err() {
            gate = FREED.wait(gate).unwrap_or_else(|e| e.into_inner());
        }
    }
    COUNT.fetch_add(1, Ordering::Relaxed);
    RuntimeGuard { _not_send: core::marker::PhantomData }
}

/// The runtime state for an embedder's entry point that touches it over many calls (a compile,
/// whose every name is interned by a call of its own): `lock`, held until the guard drops.
pub fn hold() -> RuntimeGuard {
    lock()
}

/// Makes the calling thread the owner of the runtime, with the guards it has (the VM's): what
/// `Vm::adopt_thread` does. The thread that owned it takes it again like any other thread, by
/// waiting for it.
///
/// # Safety
///
/// The runtime is held (a VM lives), and the thread that holds it no longer uses it: it holds no
/// guard of its own taken with `lock` but those it hands over, and what it did with the runtime
/// happens before this call (the host's hand-over synchronizes the two threads: a channel, a
/// join, a lock).
pub(crate) unsafe fn hand_over() {
    let _gate = GATE.lock().unwrap_or_else(|e| e.into_inner());
    assert!(OWNER.load(Ordering::Relaxed) != 0, "the runtime handed over while no VM holds it");
    OWNER.store(this_thread(), Ordering::Release);
}

/// The owner while a hand-over is under way (`hand_off`): no thread's number.
const IN_TRANSIT: u64 = u64::MAX;

/// The calling thread gives the runtime up for a hand-over, when it holds it: until a thread
/// adopts it (`hand_over`), no thread owns it (`owns_runtime` is false everywhere, `lock` waits
/// everywhere). What a host's hand-over does on the thread it leaves, so that whatever that thread
/// still drops from then on (a value kept for the host, `tsundere-vm`'s `Persistent`) is not
/// taken for the VM's own thread's.
///
/// # Safety
///
/// The calling thread no longer uses the VM, and the thread that does next adopts it before it
/// uses anything of it.
pub unsafe fn hand_off() {
    let me = this_thread();
    let _gate = GATE.lock().unwrap_or_else(|e| e.into_inner());
    if OWNER.load(Ordering::Relaxed) == me {
        OWNER.store(IN_TRANSIT, Ordering::Release);
    }
}

// ---------------------------------------------------------------------------------------------
// Allocator: size-class free lists over bump-allocated chunks.
//
// The heap can be walked (`cells`), which is how the cycle collector (`gc.rs`) finds every
// object with no list links in the objects, unlike QuickJS:
// - a chunk is cut into pages, and a page holds cells of one size class, so a walk steps through
//   a page by that size without asking a cell how large it is;
// - a free cell keeps a `Header` with `KIND_FREE`, which tells it from a live one;
// - the pages are listed (`Heap::pages`), each with its class; the cells past a class's bump
//   pointer were never handed out and are not walked;
// - a large cell (above `MAX_SMALL`) is a block of its own: the ones that can hold references
//   (objects, closures, bound functions; not strings) are listed too (`Heap::large`).
//
// On Unix the chunks come from mmap, not from malloc: Android's allocator tags the top byte of
// its pointers, which would not fit the 48-bit payload of a value.

const CLASS_SHIFT: usize = 4;
const CLASSES: usize = 32;
pub const MAX_SMALL: usize = CLASSES << CLASS_SHIFT;
const CHUNK: usize = 1 << 20;
/// What a size class takes from a chunk at a time: the heap's unit of growth (`pages`).
pub(crate) const PAGE: usize = 1 << 16;

#[repr(C)]
struct FreeCell {
    hdr: Header,
    next: *mut FreeCell,
}

pub(crate) struct Heap {
    free: [*mut FreeCell; CLASSES],
    /// Each class's page in use: the next cell never handed out, and the page's end.
    bump: [*mut u8; CLASSES],
    bump_end: [*mut u8; CLASSES],
    /// The chunk pages are cut from.
    chunk: *mut u8,
    chunk_end: *mut u8,
    /// Every page: where it starts and its class.
    pages: Vec<(*mut u8, u8)>,
    /// The large cells that can hold references.
    large: Vec<*mut u8>,
}

// On a page boundary, the free lists first: where the allocator's hot words are within a page
// must not be the linker's to decide. A store to a free-list head just before a load from an
// address with the same low 12 bits (a register, a field) stalls the load (4K aliasing), so a
// layout that put this static elsewhere cost `bench/nbody.js` a quarter of its time (253 ms
// against 200, the same sources, by which statics the build happened to place before it).
#[repr(C, align(4096))]
pub(crate) struct Runtime {
    pub heap: Heap,
    atoms: Option<Atoms>,
    symbols: Option<Symbols>,
    pub(crate) roots: Option<HashMap<(usize, u32, RootKind, bool, bool), *mut Shape>>,
    /// The shape of a new function, closure or native: the function root whose prototype is
    /// `Function.prototype` (`realm::init`). A function's own properties grow from it, apart from
    /// any plain object's (`function_root`).
    pub function_shape: *mut Shape,
    pub array_shape: *mut Shape,
    /// The shape of every proxy: no keys, no prototype, a root of its own kind (`proxy.rs`).
    pub proxy_shape: *mut Shape,
    /// What a plain object the program makes inherits from: `Object.prototype` (null while no
    /// VM runs, or when the realm has none).
    pub object_proto: *mut crate::object::Obj,
    /// Some shape ever had an accessor or a read-only property: until then a property write that
    /// adds a property need not look up the prototype chain for a setter or a read-only property
    /// it must not shadow (`property::inherited_guard`).
    pub accessors: bool,
    /// The well-known symbols that change an operation (`HOOK_*`) which the program has given
    /// some object as an own property (`property::add`): until then ToPrimitive and `instanceof`
    /// do not look for them. The realm's own do not count: they are read-only, so they stay what
    /// the realm made; `Function.prototype[Symbol.hasInstance]` is the ordinary check, and
    /// `Symbol.prototype[Symbol.toPrimitive]` is passed over (converting `Symbol.prototype`
    /// itself, a known difference). An instance of a class whose prototype has one of the
    /// realm's (`Date`) counts as soon as it is made (`Cx::new_instance_with`), so a program that
    /// makes none pays nothing for it.
    pub hooks: u8,
    /// Array.prototype's `constructor` as `Cx::plain_array_species` last found it the realm's
    /// `Array`: (the prototype's shape's address, the slot's address, the value), so that while
    /// the shape stays it compares the slot with the value and looks nothing up.
    pub(crate) array_ctor: (usize, usize, u64),
    /// What a cache that read past its receiver's shape was proved under (`shape.rs`, "The
    /// prototype epoch"): it moves when a prototype changes shape or an object becomes one.
    pub proto_epoch: u32,
    /// The lowest native stack address that a nested run of the interpreter or a recursive
    /// conversion may reach (`stack_exhausted`); 0 while no VM runs, which bounds nothing.
    /// `Vm::call` sets it from the VM's budget when the host enters.
    pub stack_limit: usize,
    /// The shapes the compiler made for object literals (`literal_shape`), by address: what a
    /// `NewObj` may name (the verifier asks, `is_literal_shape`). Their roots have no prototype,
    /// so they are never freed.
    pub(crate) literals: Option<std::collections::HashSet<usize>>,
}

pub(crate) static mut RT: Runtime = Runtime {
    heap: Heap {
        free: [core::ptr::null_mut(); CLASSES],
        bump: [core::ptr::null_mut(); CLASSES],
        bump_end: [core::ptr::null_mut(); CLASSES],
        chunk: core::ptr::null_mut(),
        chunk_end: core::ptr::null_mut(),
        pages: Vec::new(),
        large: Vec::new(),
    },
    atoms: None,
    symbols: None,
    roots: None,
    function_shape: core::ptr::null_mut(),
    array_shape: core::ptr::null_mut(),
    proxy_shape: core::ptr::null_mut(),
    object_proto: core::ptr::null_mut(),
    accessors: false,
    hooks: 0,
    array_ctor: (0, 0, 0),
    proto_epoch: 1,
    stack_limit: 0,
    literals: None,
};

#[inline(always)]
pub(crate) fn rt() -> *mut Runtime {
    &raw mut RT
}

// ---------------------------------------------------------------------------------------------
// The native stack. The interpreter does not recurse on it for JS calls; what does is a native
// function calling back into JS (`Vm::call_at`) and the conversions of nested values (an array
// inside an array, an error whose message is an error). Both measure how far the stack has
// grown since the host entered the VM against one budget, rather than counting levels: a level's
// size depends on the dispatcher, the native and the build.

/// The current native stack position: the stack pointer, or near it. The stack grows down on
/// every target the VM runs on.
#[inline(always)]
pub fn stack_position() -> usize {
    #[cfg(target_arch = "x86_64")]
    {
        let sp: usize;
        // Reads a register, touches no memory.
        unsafe { core::arch::asm!("mov {}, rsp", out(reg) sp, options(nomem, nostack, preserves_flags)) };
        sp
    }
    #[cfg(target_arch = "aarch64")]
    {
        let sp: usize;
        unsafe { core::arch::asm!("mov {}, sp", out(reg) sp, options(nomem, nostack, preserves_flags)) };
        sp
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        let probe = 0u8;
        core::hint::black_box(&probe) as *const u8 as usize
    }
}

/// Whether the native stack has grown past the budget of the running VM.
#[inline(always)]
pub(crate) fn stack_exhausted() -> bool {
    stack_position() < unsafe { (*rt()).stack_limit }
}

/// Cells handed out and returned (the `stats` feature): the reference-count balance check.
pub(crate) static mut ALLOCS: u64 = 0;
pub(crate) static mut FREES: u64 = 0;

/// Whether cells are counted (`cell_counts`): the `stats` build.
pub const STATS: bool = cfg!(feature = "stats");

/// The cells allocated and freed so far (counted in the `stats` build only; zeros otherwise).
pub fn cell_counts() -> (u64, u64) {
    let _rt = lock();
    unsafe { (ALLOCS, FREES) }
}

/// A cell of `size` bytes in 1..=MAX_SMALL: a fixed-size kind (an array header, a cell, a native)
/// or a size the caller has bounded. Anything whose size grows with its contents goes through
/// `alloc_cell`.
#[inline(always)]
pub(crate) unsafe fn alloc(size: usize) -> *mut u8 {
    unsafe {
        if cfg!(feature = "stats") {
            ALLOCS += 1;
        }
        let class = (size - 1) >> CLASS_SHIFT;
        let heap = &raw mut (*rt()).heap;
        let cell = (*heap).free[class];
        if !cell.is_null() {
            (*heap).free[class] = (*cell).next;
            cell as *mut u8
        } else {
            alloc_bump(class)
        }
    }
}

/// Where the head of the free list of the size class of `size` bytes (1..=MAX_SMALL) is: compiled
/// code pops a cell from it inline, as `alloc` does (a free cell's second word is the next one).
pub(crate) fn free_head(size: usize) -> *mut *mut u8 {
    unsafe { (&raw mut (*rt()).heap.free[(size - 1) >> CLASS_SHIFT]) as *mut *mut u8 }
}

/// The cells handed out so far, which compiled code counts too (the `stats` build's balance).
#[cfg(feature = "jit")]
pub(crate) fn alloc_counter() -> *mut u64 {
    &raw mut ALLOCS
}

#[inline(never)]
unsafe fn alloc_bump(class: usize) -> *mut u8 {
    unsafe {
        let size = (class + 1) << CLASS_SHIFT;
        let heap = &raw mut (*rt()).heap;
        if (*heap).bump[class].is_null() || (*heap).bump[class].add(size) > (*heap).bump_end[class] {
            // The class's page is full (what is left of it is smaller than a cell): a new one.
            if (*heap).chunk.is_null() || (*heap).chunk.add(PAGE) > (*heap).chunk_end {
                let chunk = chunk_alloc();
                if chunk.is_null() {
                    crate::vm::out_of_memory(CHUNK);
                }
                (*heap).chunk = chunk;
                (*heap).chunk_end = chunk.add(CHUNK);
            }
            let page = (*heap).chunk;
            (*heap).chunk = page.add(PAGE);
            (*heap).pages.push((page, class as u8));
            (*heap).bump[class] = page;
            (*heap).bump_end[class] = page.add(PAGE);
        }
        let p = (*heap).bump[class];
        (*heap).bump[class] = p.add(size);
        p
    }
}

/// How many pages the heap has taken. Freed cells are reused before a page is taken, so the
/// number grows only when what lives (and what is dead in cycles) outgrows all it ever had.
pub(crate) fn pages() -> usize {
    unsafe { (*rt()).heap.pages.len() }
}

/// Every cell of the heap that can hold references and was ever handed out, to `f`: the small
/// ones page by page (free ones included: `KIND_FREE`), then the large ones. `f` must not
/// allocate or free (the walk reads the heap's own lists).
pub(crate) unsafe fn cells(mut f: impl FnMut(*mut Header)) {
    unsafe {
        let heap = &raw const (*rt()).heap;
        for &(page, class) in (*heap).pages.iter() {
            let class = class as usize;
            let size = (class + 1) << CLASS_SHIFT;
            // The class's page in use ends at its bump pointer; a full one at its last whole cell.
            let end = if (*heap).bump_end[class] == page.add(PAGE) { (*heap).bump[class] } else { page.add(PAGE) };
            let mut p = page;
            while p.add(size) <= end {
                f(p as *mut Header);
                p = p.add(size);
            }
        }
        for &p in (*heap).large.iter() {
            f(p as *mut Header);
        }
    }
}

#[cfg(unix)]
unsafe fn chunk_alloc() -> *mut u8 {
    unsafe {
        let p = libc::mmap(
            core::ptr::null_mut(),
            CHUNK,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        );
        if p == libc::MAP_FAILED { core::ptr::null_mut() } else { p as *mut u8 }
    }
}

#[cfg(not(unix))]
unsafe fn chunk_alloc() -> *mut u8 {
    unsafe { std::alloc::alloc(std::alloc::Layout::from_size_align_unchecked(CHUNK, 16)) }
}

#[inline(always)]
pub(crate) unsafe fn free(p: *mut u8, size: usize) {
    unsafe { free_to(p, free_head(size)) }
}

/// `free` of a cell into the free list at `head`, its size class's (`free_head`, which a shape may
/// keep: `Shape::free_list`): marked free, then pushed.
#[inline(always)]
pub(crate) unsafe fn free_to(p: *mut u8, head: *mut *mut u8) {
    unsafe {
        if cfg!(feature = "stats") {
            FREES += 1;
        }
        let cell = p as *mut FreeCell;
        (*cell).hdr.kind = KIND_FREE;
        (*cell).next = *head as *mut FreeCell;
        *head = cell as *mut u8;
    }
}

// Cells of any size: strings, closures (by their captured cells), plain objects (by their inline
// slots: a literal's or a builtin table's properties). The size classes up to `MAX_SMALL`, a
// block of their own above it, freed by size, which the kind recomputes from the cell (a string's
// length, a closure's count, an object's shape).

/// The bytes a cell of `size` gets: its size class's up to `MAX_SMALL`, exactly `size` above.
/// A cell may grow within them (`string::append`): it is freed by a size of the same class.
#[inline(always)]
pub(crate) fn cell_room(size: usize) -> usize {
    if size <= MAX_SMALL { (((size - 1) >> CLASS_SHIFT) + 1) << CLASS_SHIFT } else { size }
}

/// A cell of any size that can hold references (an object, a closure, a bound function): a
/// large one is listed for the heap walk (`cells`).
#[inline(always)]
pub(crate) unsafe fn alloc_cell(size: usize) -> *mut u8 {
    unsafe {
        if size <= MAX_SMALL {
            alloc(size)
        } else {
            let p = alloc_large(size);
            (*rt()).heap.large.push(p);
            p
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn free_cell(p: *mut u8, size: usize) {
    unsafe {
        if size <= MAX_SMALL {
            free(p, size)
        } else {
            unlist_large(p);
            free_large(p, size)
        }
    }
}

/// Takes a large cell off the list. A linear search: such cells are few (an object with more
/// than sixty inline slots, a closure of as many captures) and are freed rarely.
#[cold]
#[inline(never)]
unsafe fn unlist_large(p: *mut u8) {
    unsafe {
        let large = &mut (*rt()).heap.large;
        if let Some(at) = large.iter().rposition(|q| *q == p) {
            large.swap_remove(at);
        }
    }
}

/// A string's cell (or a BigInt's): it holds no reference, so a large one is not listed.
#[inline(always)]
pub(crate) unsafe fn alloc_string(size: usize) -> *mut u8 {
    unsafe { if size <= MAX_SMALL { alloc(size) } else { alloc_large(size) } }
}

/// `alloc_string`, but null when the system refuses a large block: a string a program builds
/// (`string::try_alloc`), whose maker raises JS's RangeError for it. A cell of the size classes
/// is the heap's (`out_of_memory` when its page cannot be had).
#[inline(always)]
pub(crate) unsafe fn try_alloc_string(size: usize) -> *mut u8 {
    unsafe { if size <= MAX_SMALL { alloc(size) } else { try_alloc_large(size) } }
}

#[inline(always)]
pub(crate) unsafe fn free_string(p: *mut u8, size: usize) {
    unsafe {
        if size <= MAX_SMALL {
            free(p, size)
        } else {
            free_large(p, size)
        }
    }
}

#[cold]
#[inline(never)]
unsafe fn alloc_large(size: usize) -> *mut u8 {
    unsafe {
        let p = try_alloc_large(size);
        if p.is_null() {
            crate::vm::out_of_memory(size);
        }
        p
    }
}

/// A block of the system's of `size` bytes, null when it refuses it.
#[cold]
#[inline(never)]
unsafe fn try_alloc_large(size: usize) -> *mut u8 {
    unsafe {
        let p = large_alloc(size);
        if cfg!(feature = "stats") && !p.is_null() {
            ALLOCS += 1;
        }
        p
    }
}

#[cold]
#[inline(never)]
unsafe fn free_large(p: *mut u8, size: usize) {
    unsafe {
        if cfg!(feature = "stats") {
            FREES += 1;
        }
        large_free(p, size)
    }
}

// Like the chunks: mmap on Unix, where malloc's pointers can carry a tag in the top byte.
#[cfg(unix)]
unsafe fn large_alloc(size: usize) -> *mut u8 {
    unsafe {
        let p = libc::mmap(
            core::ptr::null_mut(),
            size,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        );
        if p == libc::MAP_FAILED { core::ptr::null_mut() } else { p as *mut u8 }
    }
}

#[cfg(unix)]
unsafe fn large_free(p: *mut u8, size: usize) {
    unsafe {
        libc::munmap(p as *mut libc::c_void, size);
    }
}

#[cfg(not(unix))]
unsafe fn large_alloc(size: usize) -> *mut u8 {
    unsafe { std::alloc::alloc(std::alloc::Layout::from_size_align_unchecked(size, 16)) }
}

#[cfg(not(unix))]
unsafe fn large_free(p: *mut u8, size: usize) {
    unsafe { std::alloc::dealloc(p, std::alloc::Layout::from_size_align_unchecked(size, 16)) }
}

// ---------------------------------------------------------------------------------------------
// Atoms: interned property names. The compiler interns at compile time, so the interpreter only
// ever compares integers; a string used as a key at run time is interned once and remembers its
// atom (`string::atom_of`).
//
// A name is kept as WTF-8 bytes: a JS string can hold lone surrogates, which UTF-8 cannot encode,
// and a well-formed string is plain UTF-8, so `intern(&str)` and the lookup from a string value
// agree. Atoms are never freed.
//
// The table is open addressing with linear probing, a slot holding the atom and the hash of its
// name, kept at most half full. A run-time key that is a fresh string (`counts[w]` with `w` just
// made) is looked up by its bytes every time, so the hash is a fast non-cryptographic one
// (`name_hash`: a word at a time, folded multiplies) and a probe compares the stored hash before
// the bytes. A miss leaves the probe at the free slot that an insert of the same name takes.

struct Atoms {
    names: Vec<&'static [u8]>,
    /// `(atom + 1) << 32 | hash` per slot, 0 for a free one; a power of two long.
    slots: Vec<u64>,
    /// The string value of an atom, once one was asked for (`atom_string`); `UNDEFINED`: none yet.
    strings: Vec<Value>,
}

const ATOM_SLOTS: usize = 1024;

/// A 64 x 64 -> 128-bit product with its halves folded: every bit of the inputs reaches the
/// middle bits, and so the low half of the result (foldhash's and wyhash's mixing step).
#[inline(always)]
fn fold_mul(x: u64, y: u64) -> u64 {
    let p = x as u128 * y as u128;
    p as u64 ^ (p >> 64) as u64
}

/// The hash of a name: its bytes 8 at a time, the last word or the 1–7 bytes left read
/// overlapping, the length in the seed.
#[inline]
fn name_hash(b: &[u8]) -> u32 {
    const K0: u64 = 0x243f_6a88_85a3_08d3;
    const K1: u64 = 0x1319_8a2e_0370_7344;
    let n = b.len();
    let p = b.as_ptr();
    let rd8 = |i: usize| unsafe { (p.add(i) as *const u64).read_unaligned() };
    let rd4 = |i: usize| unsafe { (p.add(i) as *const u32).read_unaligned() } as u64;
    let mut h = (n as u64).wrapping_mul(K1) ^ K0;
    let mut i = 0;
    while i + 8 < n {
        h = fold_mul(h ^ rd8(i), K1);
        i += 8;
    }
    // The last 1..=8 bytes (or none): each read stays inside the name and covers every byte.
    let rest = n - i;
    let w = if rest == 8 {
        rd8(i)
    } else if rest >= 4 {
        rd4(i) | rd4(n - 4) << 32
    } else if rest > 0 {
        b[i] as u64 | (b[i + rest / 2] as u64) << 8 | (b[n - 1] as u64) << 16
    } else {
        0
    };
    fold_mul(h ^ w, K0) as u32
}

impl Atoms {
    /// The atom named `b` (`Ok`), or the free slot where it would go (`Err`).
    #[inline]
    fn probe(&self, b: &[u8], hash: u32) -> Result<u32, usize> {
        let mask = self.slots.len() - 1;
        let mut i = hash as usize & mask;
        loop {
            // In bounds: masked by the length, a power of two.
            let slot = unsafe { *self.slots.get_unchecked(i) };
            if slot == 0 {
                return Err(i);
            }
            if slot as u32 == hash {
                let id = (slot >> 32) as u32 - 1;
                if crate::string::bytes_eq(unsafe { self.names.get_unchecked(id as usize) }, b) {
                    return Ok(id);
                }
            }
            i = (i + 1) & mask;
        }
    }

    /// A new atom named `b`, put into the free slot `at` that a probe for it ended on.
    fn insert(&mut self, b: &[u8], hash: u32, at: usize) -> u32 {
        let name: &'static [u8] = Box::leak(b.to_vec().into_boxed_slice());
        let id = self.names.len() as u32;
        self.names.push(name);
        self.slots[at] = (id as u64 + 1) << 32 | hash as u64;
        if self.names.len() * 2 > self.slots.len() {
            self.grow();
        }
        id
    }

    /// Twice the slots, each atom moved by its stored hash.
    #[cold]
    fn grow(&mut self) {
        let n = 2 * self.slots.len();
        let old = core::mem::replace(&mut self.slots, vec![0; n]);
        let mask = self.slots.len() - 1;
        for slot in old.into_iter().filter(|s| *s != 0) {
            let mut i = slot as u32 as usize & mask;
            while self.slots[i] != 0 {
                i = (i + 1) & mask;
            }
            self.slots[i] = slot;
        }
    }
}

/// Atoms with fixed ids: `length`, the results of `typeof`, and the names the VM reads itself
/// (`F.prototype`, an error's `name` and `message`, the methods ToPrimitive calls, the
/// `constructor` a prototype gets, `__proto__`, which it does not have: `props::missing`).
pub const ATOM_LENGTH: u32 = 0;
pub const ATOM_UNDEFINED: u32 = 1;
pub const ATOM_OBJECT: u32 = 2;
pub const ATOM_BOOLEAN: u32 = 3;
pub const ATOM_NUMBER: u32 = 4;
pub const ATOM_STRING: u32 = 5;
pub const ATOM_FUNCTION: u32 = 6;
pub const ATOM_PROTOTYPE: u32 = 7;
pub const ATOM_NAME: u32 = 8;
pub const ATOM_MESSAGE: u32 = 9;
pub const ATOM_TO_STRING: u32 = 10;
pub const ATOM_VALUE_OF: u32 = 11;
pub const ATOM_CONSTRUCTOR: u32 = 12;
pub const ATOM_PROTO: u32 = 13;
pub const ATOM_SYMBOL: u32 = 14;
pub const ATOM_DESCRIPTION: u32 = 15;
pub const ATOM_NEXT: u32 = 16;
pub const ATOM_DONE: u32 = 17;
pub const ATOM_VALUE: u32 = 18;
pub const ATOM_RETURN: u32 = 19;
pub const ATOM_GET: u32 = 20;
pub const ATOM_SET: u32 = 21;
pub const ATOM_HAS: u32 = 22;
pub const ATOM_DELETE_PROPERTY: u32 = 23;
pub const ATOM_APPLY: u32 = 24;
pub const ATOM_BYTE_LENGTH: u32 = 25;
pub const ATOM_BYTE_OFFSET: u32 = 26;
pub const ATOM_BUFFER: u32 = 27;
pub const ATOM_THROW: u32 = 28;
const PREDEFINED: [&str; 29] = [
    "length",
    "undefined",
    "object",
    "boolean",
    "number",
    "string",
    "function",
    "prototype",
    "name",
    "message",
    "toString",
    "valueOf",
    "constructor",
    "__proto__",
    "symbol",
    "description",
    "next",
    "done",
    "value",
    "return",
    "get",
    "set",
    "has",
    "deleteProperty",
    "apply",
    "byteLength",
    "byteOffset",
    "buffer",
    "throw",
];

/// The atom table, made on first use. A pointer, not a reference: each use borrows the table for
/// that one operation, so no borrow is alive across a call that could reach the table again
/// (`atom_string` makes a string, whose release can run anything).
fn atoms() -> *mut Atoms {
    unsafe {
        let slot = &raw mut (*rt()).atoms;
        if (*slot).is_none() {
            let mut a = Atoms { names: Vec::new(), slots: vec![0; ATOM_SLOTS], strings: Vec::new() };
            for name in PREDEFINED {
                let (b, hash) = (name.as_bytes(), name_hash(name.as_bytes()));
                if let Err(at) = a.probe(b, hash) {
                    a.insert(b, hash, at);
                }
            }
            *slot = Some(a);
        }
        match &mut *slot {
            Some(a) => a,
            None => unreachable!(),
        }
    }
}

pub(crate) fn intern(s: &str) -> u32 {
    intern_wtf8(s.as_bytes())
}

/// The atom of a name given as WTF-8.
pub(crate) fn intern_wtf8(s: &[u8]) -> u32 {
    unsafe {
        let a = atoms();
        let hash = name_hash(s);
        match (*a).probe(s, hash) {
            Ok(id) => id,
            Err(at) => (*a).insert(s, hash, at),
        }
    }
}

/// The atom of a name that was interned before, without interning it. A name that never was
/// cannot be on any shape, so a read that finds nothing here finds nothing anywhere: reads use
/// this, and only writes (and the compiler) intern, so that looking up names that do not exist
/// (a loop over missing numeric keys) does not grow the table, which is never freed.
pub(crate) fn find_wtf8(s: &[u8]) -> Option<u32> {
    unsafe { (*atoms()).probe(s, name_hash(s)).ok() }
}

/// How many names have atoms: an atom below it names one (what the verifier asks of an atom in
/// bytecode, which the interpreter reads without a check).
pub(crate) fn atom_count() -> u32 {
    unsafe { (&(*atoms()).names).len() as u32 }
}

/// The name as WTF-8; of a symbol's key the empty name (it is no string's atom, and no array
/// index, which is what the callers ask the name for).
pub(crate) fn atom_wtf8(id: u32) -> &'static [u8] {
    if is_symbol_key(id) {
        return b"";
    }
    // The names are leaked boxes: the slice outlives the borrow of the table.
    unsafe { (&(*atoms()).names)[id as usize] }
}

/// The name for a message: a lone surrogate shows as U+FFFD; a symbol as `Symbol(description)`.
pub(crate) fn atom_name(id: u32) -> String {
    if is_symbol_key(id) {
        return symbol_text(id);
    }
    crate::string::wtf8_to_utf8_lossy(atom_wtf8(id))
}

/// The name as a string value (owned). Made on first use and kept: `typeof` answers with these.
/// Of a symbol's key, `[description]`: the name JS gives a function defined under it.
pub(crate) fn atom_string(id: u32) -> Value {
    if is_symbol_key(id) {
        let d = symbol_description(id).unwrap_or_default();
        let mut u: Vec<u16> = vec![b'[' as u16];
        u.extend_from_slice(&d);
        u.push(b']' as u16);
        return crate::build::string(&u);
    }
    unsafe {
        let a = atoms();
        let i = id as usize;
        if (*a).strings.len() <= i {
            (*a).strings.resize(i + 1, Value::UNDEFINED);
        }
        if (&(*a).strings)[i] == Value::UNDEFINED {
            let name = (&(*a).names)[i];
            let v = crate::string::from_atom(id, name);
            (&mut (*a).strings)[i] = v;
        }
        let v = (&(*a).strings)[i];
        incref(v);
        v
    }
}

/// Drops the strings `atom_string` keeps (they are made again on demand): the end of a run, so
/// that the count balance sees nothing live.
pub(crate) fn release_atom_strings() {
    let strings = unsafe { core::mem::take(&mut (*atoms()).strings) };
    for v in strings {
        if v.is_heap() {
            unsafe { decref(v) };
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Symbols
//
// A symbol is a property key that is no string: its key is a number of its own, in the half of
// the atom space no name is interned in (`SYMBOL_BIT`), so shapes, the property paths and the
// caches treat it as any other key, and one test tells the two apart where it matters
// (enumeration skips symbols, a symbol is never an array index). A symbol value is that key
// under its own tag (`Value::symbol`): an immediate, compared by its bits, not refcounted.
//
// A symbol is never freed: a program that makes symbols without end grows this table, as one
// that makes names without end grows the atoms.

/// The bit that makes a property key a symbol's.
pub const SYMBOL_BIT: u32 = 1 << 31;

/// The well-known symbols, made with the table, in this order.
pub const SYM_ITERATOR: u32 = SYMBOL_BIT;
pub const SYM_ASYNC_ITERATOR: u32 = SYMBOL_BIT | 1;
pub const SYM_HAS_INSTANCE: u32 = SYMBOL_BIT | 2;
pub const SYM_TO_PRIMITIVE: u32 = SYMBOL_BIT | 3;
pub const SYM_TO_STRING_TAG: u32 = SYMBOL_BIT | 4;
pub const SYM_MATCH: u32 = SYMBOL_BIT | 5;
pub const SYM_MATCH_ALL: u32 = SYMBOL_BIT | 6;
pub const SYM_REPLACE: u32 = SYMBOL_BIT | 7;
pub const SYM_SEARCH: u32 = SYMBOL_BIT | 8;
pub const SYM_SPLIT: u32 = SYMBOL_BIT | 9;
/// The three nothing in the VM consults but the hooks: a builtin's getter (`get [Symbol.species]`)
/// or a value of `Symbol`'s.
pub const SYM_SPECIES: u32 = SYMBOL_BIT | 10;
pub const SYM_IS_CONCAT_SPREADABLE: u32 = SYMBOL_BIT | 11;
pub const SYM_UNSCOPABLES: u32 = SYMBOL_BIT | 12;
const WELL_KNOWN: [&str; 13] = [
    "Symbol.iterator",
    "Symbol.asyncIterator",
    "Symbol.hasInstance",
    "Symbol.toPrimitive",
    "Symbol.toStringTag",
    "Symbol.match",
    "Symbol.matchAll",
    "Symbol.replace",
    "Symbol.search",
    "Symbol.split",
    "Symbol.species",
    "Symbol.isConcatSpreadable",
    "Symbol.unscopables",
];

/// `Runtime::hooks`: a program's object has an own `[Symbol.toPrimitive]` / `[Symbol.hasInstance]`
/// / `[Symbol.species]` / `[Symbol.isConcatSpreadable]` (the last two: `Cx::plain_array_species`,
/// `Cx::spreadable_is_array`).
pub(crate) const HOOK_TO_PRIMITIVE: u8 = 1;
pub(crate) const HOOK_HAS_INSTANCE: u8 = 2;
pub(crate) const HOOK_SPECIES: u8 = 4;
pub(crate) const HOOK_SPREADABLE: u8 = 8;
/// A property named by an index was added to the realm's `Object.prototype` or
/// `Array.prototype` (`property::add`): until then an index past an array's length reads
/// undefined without a lookup (`interp::elems`).
pub(crate) const HOOK_INDEXED_PROTO: u8 = 16;

/// The keys no program can spell (`native::Name::internal`): symbols made with the table that no
/// value of the program's is, which `Object.getOwnPropertySymbols` does not list. A builtin keeps
/// the state of its objects under them (an iterator's position). More of them are made at run
/// time (`new_internal_symbol`: a `WeakMap`'s key).
pub const SYM_INTERNAL: u32 = SYMBOL_BIT | WELL_KNOWN.len() as u32;
pub const INTERNAL_KEYS: u32 = 4;
/// The VM's own internal keys, after the builtins': a function whose `length` (`name`) was
/// deleted has a hidden property under the first (second), so that the value the function
/// would answer without a slot is not read again (`func::gone`).
pub(crate) const VM_KEYS: u32 = 2;
pub(crate) const SYM_GONE_LENGTH: u32 = SYM_INTERNAL + INTERNAL_KEYS;
pub(crate) const SYM_GONE_NAME: u32 = SYM_INTERNAL + INTERNAL_KEYS + 1;

/// Whether a property key is a symbol's (`u32::MAX` is no key: a dictionary shape's hole, a
/// string without an atom).
#[inline(always)]
pub fn is_symbol_key(key: u32) -> bool {
    key & SYMBOL_BIT != 0 && key != u32::MAX
}

/// Whether a property key is one no program can spell: one of the table's (`SYM_INTERNAL`) or
/// one made at run time (`new_internal_symbol`). No listing of keys, copy, spread or JSON shows
/// such a key (`own::symbol_keys` asks this), and no program has its symbol as a value.
#[inline(always)]
pub fn is_internal_key(key: u32) -> bool {
    (SYM_INTERNAL..SYM_INTERNAL + INTERNAL_KEYS + VM_KEYS).contains(&key) || (is_symbol_key(key) && made_internal(key))
}

#[inline(never)]
fn made_internal(key: u32) -> bool {
    unsafe { (&(*symbols()).internal).get((key & !SYMBOL_BIT) as usize).copied().unwrap_or(false) }
}

/// Notes a symbol-keyed property added to an object (`property::add`): `Runtime::hooks`.
#[inline(always)]
pub(crate) fn note_symbol_key(key: u32) {
    let hook = match key {
        SYM_TO_PRIMITIVE => HOOK_TO_PRIMITIVE,
        SYM_HAS_INSTANCE => HOOK_HAS_INSTANCE,
        SYM_SPECIES => HOOK_SPECIES,
        SYM_IS_CONCAT_SPREADABLE => HOOK_SPREADABLE,
        _ => return,
    };
    unsafe { (*rt()).hooks |= hook };
}

/// Whether some object of the program's has an own property under the hook's symbol.
#[inline(always)]
pub(crate) fn hooked(hook: u8) -> bool {
    unsafe { (*rt()).hooks & hook != 0 }
}

#[derive(Default)]
pub(crate) struct Symbols {
    /// Each symbol's description, as UTF-16 units (`None`: `Symbol()`).
    descriptions: Vec<Option<Box<[u16]>>>,
    /// Whether each symbol is one no program can spell (`is_internal_key`), by number.
    internal: Vec<bool>,
    /// `Symbol.for`: the registry's key (an atom) to its symbol, and back.
    registry: HashMap<u32, u32>,
    registered: HashMap<u32, u32>,
}

fn symbols() -> *mut Symbols {
    unsafe {
        let slot = &raw mut (*rt()).symbols;
        if (*slot).is_none() {
            let mut t = Symbols::default();
            for name in WELL_KNOWN {
                t.descriptions.push(Some(name.encode_utf16().collect()));
                t.internal.push(false);
            }
            for i in 0..INTERNAL_KEYS + VM_KEYS {
                t.descriptions.push(Some(format!("[[internal {i}]]").encode_utf16().collect()));
                t.internal.push(true);
            }
            *slot = Some(t);
        }
        match &mut *slot {
            Some(t) => t,
            None => unreachable!(),
        }
    }
}

/// A new symbol's key; `None` once the table is full (`add_symbol`).
pub(crate) fn new_symbol(description: Option<&[u16]>) -> Option<u32> {
    add_symbol(description.map(|d| d.into()), false)
}

/// A new symbol's key that no program can spell (`is_internal_key`): never a program's value,
/// never listed, so it needs no description. Never freed, as no symbol is. `None` once the table
/// is full.
pub(crate) fn new_internal_symbol() -> Option<u32> {
    add_symbol(None, true)
}

/// A new private name's key (`interp/private.rs`): internal as `new_internal_symbol`'s, with a
/// description that only the VM's messages show (`#x`, or the class's name for a brand). `None`
/// once the table is full.
pub(crate) fn new_private_symbol(description: &[u16]) -> Option<u32> {
    add_symbol(Some(description.into()), true)
}

/// A symbol's key is its index with `SYMBOL_BIT` set, so the table holds 2^31 - 1 of them: past
/// that a new symbol is `None`, which its maker raises as a RangeError (`throw_symbols_full`).
fn add_symbol(description: Option<Box<[u16]>>, internal: bool) -> Option<u32> {
    unsafe {
        let t = symbols();
        let n = (*t).descriptions.len() as u32;
        if n >= SYMBOL_BIT - 1 {
            return None;
        }
        (*t).descriptions.push(description);
        (*t).internal.push(internal);
        Some(SYMBOL_BIT | n)
    }
}

/// The RangeError of a symbol the full table has no room for (`add_symbol`); `EXCEPTION`.
#[cold]
#[inline(never)]
pub(crate) unsafe fn throw_symbols_full(vm: *mut crate::vm::Vm) -> Value {
    unsafe { (*vm).throw_range_error(&crate::error::unsupported("more than 2^31 symbols")) }
}

/// A symbol's description (`None`: it has none).
pub(crate) fn symbol_description(key: u32) -> Option<Vec<u16>> {
    unsafe { (&(*symbols()).descriptions)[(key & !SYMBOL_BIT) as usize].as_ref().map(|d| d.to_vec()) }
}

/// `Symbol(description)`: a symbol in a message or in output.
pub(crate) fn symbol_text(key: u32) -> String {
    format!("Symbol({})", String::from_utf16_lossy(&symbol_description(key).unwrap_or_default()))
}

/// `Symbol.for(name)`: the registry's symbol for the name with atom `name`, made on first use;
/// `None` when it is new and the table is full.
pub(crate) fn symbol_for(name: u32, description: &[u16]) -> Option<u32> {
    unsafe {
        if let Some(k) = (*symbols()).registry.get(&name) {
            return Some(*k);
        }
        let k = new_symbol(Some(description))?;
        let t = symbols();
        (*t).registry.insert(name, k);
        (*t).registered.insert(k, name);
        Some(k)
    }
}

/// `Symbol.keyFor(sym)`: the atom of the registry's name for the symbol, if it is registered.
pub(crate) fn symbol_key_for(key: u32) -> Option<u32> {
    unsafe { (*symbols()).registered.get(&key).copied() }
}

// Shapes live in `shape.rs`; their roots are part of the runtime state (`Runtime::roots`).
pub use crate::shape::{ACCESSOR, FIXED, HIDDEN, Integrity, READONLY, Shape};
pub(crate) use crate::shape::{RootKind, function_root, literal_shape, object_shape, root, root_shape};

#[cfg(test)]
mod tests {
    /// The table grows (a program's run rarely interns enough names to make it) and keeps every
    /// atom: names that differ in one byte, at any position and of any length, are different
    /// atoms, each found again by its name, and a name never interned is not found.
    #[test]
    fn atoms_survive_growth() {
        let _rt = super::lock();
        let mut names = Vec::new();
        for len in 1..=40 {
            for at in 0..len {
                let mut name = vec![b'a'; len];
                name[0] = b'#';
                name[at] = b'z';
                names.push(name);
            }
        }
        names.extend((0..4000).map(|i| format!("atoms-test-{i}").into_bytes()));
        let ids: Vec<u32> = names.iter().map(|n| super::intern_wtf8(n)).collect();
        let mut seen = std::collections::HashSet::new();
        for (name, &id) in names.iter().zip(&ids) {
            assert!(seen.insert(id), "two names got atom {id}");
            assert_eq!(super::find_wtf8(name), Some(id));
            assert_eq!(super::intern_wtf8(name), id);
            assert_eq!(super::atom_wtf8(id), &name[..]);
        }
        assert_eq!(super::find_wtf8(b"atoms-test-4000"), None);
        assert_eq!(super::find_wtf8(b"length"), Some(super::ATOM_LENGTH));
    }
}
