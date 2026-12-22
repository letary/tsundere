//! The cycle collector: frees what reference counts cannot, objects that keep each other alive
//! and that nothing else reaches.
//!
//! **Trial deletion over the whole heap**, as QuickJS does it. A tracing collector starts from
//! roots, and this engine has no list of them: the host owns values by count alone, and so do
//! the builtins' handles on the native stack. Trial deletion needs none, because a reference
//! from outside the heap shows as a count no cell accounts for:
//!
//! 1. *Subtract.* For every cell that can hold references, each value it holds loses one count.
//!    What is left on a cell is what the heap does not explain: the registers, the host, the
//!    VM's own lists (globals, module slots, jobs).
//! 2. *Restore.* A cell with a count left is alive, and so is everything reached from it: each
//!    gets back the counts the live cells hold on it.
//! 3. *Free.* What was not reached is garbage: cells held only by each other. They get their
//!    counts back, each is pinned, emptied of what it holds, and unpinned: the last count gone,
//!    the ordinary `free_one` frees an empty cell.
//!
//! **What a cell holds** is `children`, which must mirror `object::free_one`: every value that
//! function releases, this one names, once per count. The rule that keeps the collector sound
//! is the one of `native::Trace`: naming a value the cell does not hold a count on would free it
//! under its owner; leaving one out only keeps it (and what it reaches) alive. Strings and BigInts
//! hold nothing and are never named: a dead cell's strings and BigInts are released when it is
//! emptied.
//!
//! **Finding the cells** is `rt::cells`: the heap's pages are of one size class each, so they
//! are walked with no help from the cells; a mutator pays nothing for the collector.
//!
//! **The mark** of step 2 is the top bit of the count, which no count reaches. Counts are
//! changed in place and are true again when the collector returns.
//!
//! **Contexts.** A context's prototypes are held by its state, a count each, and by the objects that
//! inherit from them through their shapes, with no count (`Shape::counted` is for a program's
//! own prototypes). For a context the host has freed, the state's counts are taken off in step 1
//! like any cell's, and step 2 follows the uncounted reference of a live object to its
//! prototype. A freed context one of whose prototypes is reached that way is still in use, all of
//! it (its prototypes reach each other); one none of whose prototypes is reached is dead: its
//! prototypes are garbage like any other, and its state is dropped. A closure points into its
//! module's code the same uncounted way: a freed context's module with no live closure is dropped
//! after the dead closures are. The current context is never taken (the statics are its state).
//!
//! **When.** `Vm::collect`: the host calls it (a context freed, a collection asked for), a
//! program can (`gc()`), the VM's drop does, and the VM does by itself when the heap has grown
//! by half since the last collection, at the host's next call into it (`collect_if_grown`). A
//! program that runs as one long call (the command line's) is never collected by itself. The
//! host sets how far the heap grows before that, or turns it off (`Vm::set_auto_collect`). A
//! collection is safe wherever counts are consistent, which is everywhere a native function
//! runs: what the interpreter and the natives are using is held by a count outside the heap, or
//! reached from something that is, so it is never garbage.

use crate::object::{
    Accessor, Array, Bound, Cell, Closure, HOST, Header, KIND_ACCESSOR, KIND_ARRAY, KIND_BOUND, KIND_CELL, KIND_CLOSURE, KIND_NATIVE,
    KIND_OBJECT, KIND_PROXY, Native, Object, Proxy, bound_args, decref, decref_if_heap, host_empty, host_values, inline_slots, upvalues,
};
use crate::rt;
use crate::typedarray::{KIND_TYPED, Typed};
use crate::value::Value;

/// The mark of a cell reached in step 2.
const MARK: u32 = 1 << 31;

/// Whether a cell of this kind can hold references.
fn holds(kind: u8) -> bool {
    matches!(kind, KIND_CLOSURE | KIND_NATIVE | KIND_OBJECT | KIND_ARRAY | KIND_CELL | KIND_BOUND | KIND_ACCESSOR | KIND_PROXY | KIND_TYPED)
}

/// The cell of a value that can hold references (anything on the heap but a string or a BigInt).
#[inline(always)]
fn cell_of(v: Value) -> Option<*mut Header> {
    (v.is_heap() && !v.is_string() && !v.is_bigint()).then(|| v.ptr::<Header>() as *mut Header)
}

/// The named properties of an object, a function, an array or a typed array, and the count its
/// shape holds on its prototype: what `object::release_extra` releases. `cap` of them are
/// inline (a plain object's).
unsafe fn properties(o: *mut Object, cap: usize, f: &mut dyn FnMut(*mut Value)) {
    unsafe {
        let shape = &*(*o).obj.shape;
        let n = shape.keys.len();
        let slots = inline_slots(o);
        for j in 0..n.min(cap) {
            f(slots.add(j));
        }
        for j in 0..n.saturating_sub(cap) {
            f((*o).extra.add(j));
        }
    }
}

/// Every place of `h` that holds a counted value which may be a cell, to `f`. The count a
/// shape holds on its prototype has no place: it is `counted_proto`.
unsafe fn places(h: *mut Header, f: &mut dyn FnMut(*mut Value)) {
    unsafe {
        match (*h).kind {
            KIND_OBJECT => {
                let o = h as *mut Object;
                properties(o, (*(*o).obj.shape).inline_cap as usize, f);
            }
            KIND_ARRAY => {
                let a = h as *mut Array;
                for j in 0..(*a).len as usize {
                    f((*a).elems.add(j));
                }
                properties(h as *mut Object, 0, f);
            }
            KIND_CLOSURE => {
                properties(h as *mut Object, 0, f);
                let up = upvalues(h as *mut Closure);
                for j in 0..(*h).c as usize {
                    f(up.add(j));
                }
            }
            KIND_CELL => f(&raw mut (*(h as *mut Cell)).value),
            KIND_NATIVE => {
                properties(h as *mut Object, 0, f);
                f(&raw mut (*(h as *mut Native)).prototype);
            }
            KIND_BOUND => {
                properties(h as *mut Object, 0, f);
                let b = h as *mut Bound;
                f(&raw mut (*b).target);
                f(&raw mut (*b).this);
                for j in 0..(*b).nargs as usize {
                    f(bound_args(b).add(j));
                }
            }
            KIND_TYPED => {
                properties(h as *mut Object, 0, f);
                f(Typed::buffer_place(h as *mut Typed));
            }
            KIND_PROXY => {
                // Its private fields, if a class gave it any (`interp/private.rs`).
                properties(h as *mut Object, 0, f);
                let p = h as *mut Proxy;
                f(&raw mut (*p).target);
                f(&raw mut (*p).handler);
            }
            KIND_ACCESSOR => {
                let a = h as *mut Accessor;
                f(&raw mut (*a).get);
                f(&raw mut (*a).set);
            }
            _ => {}
        }
    }
}

/// The prototype an object's shape holds a count on for it (`Shape::counted`), if any.
unsafe fn counted_proto(h: *mut Header) -> Option<*mut Header> {
    unsafe {
        if matches!((*h).kind, KIND_CELL | KIND_ACCESSOR) {
            return None;
        }
        let shape = &*(*(h as *mut Object)).obj.shape;
        (shape.counted && !shape.proto.is_null()).then_some(shape.proto as *mut Header)
    }
}

/// Every cell `h` holds a count on, once per count.
unsafe fn children(h: *mut Header, f: &mut dyn FnMut(*mut Header)) {
    unsafe {
        places(h, &mut |p| {
            if let Some(c) = cell_of(*p) {
                f(c);
            }
        });
        if let Some(p) = counted_proto(h) {
            f(p);
        }
        if (*h).kind == KIND_OBJECT && (*h).b & HOST != 0 {
            host_values(h as *mut Object, &mut |v| {
                if let Some(c) = cell_of(v.raw()) {
                    f(c);
                }
            });
        }
    }
}

/// Releases what a dead cell holds, so that it is in no cycle: every place is left undefined.
/// What has no place stays for `free_one`: the count on the prototype (the prototype is emptied
/// in its turn) and a closure's captured cells (each cell is emptied in its turn).
unsafe fn empty(h: *mut Header) {
    unsafe {
        match (*h).kind {
            // `free_one` releases a closure's cells without asking what they are.
            KIND_CLOSURE => properties(h as *mut Object, 0, &mut |p| decref_if_heap(core::mem::replace(&mut *p, Value::UNDEFINED))),
            // A typed array's buffer likewise; a buffer holds nothing.
            KIND_TYPED => properties(h as *mut Object, 0, &mut |p| decref_if_heap(core::mem::replace(&mut *p, Value::UNDEFINED))),
            _ => places(h, &mut |p| decref_if_heap(core::mem::replace(&mut *p, Value::UNDEFINED))),
        }
        if (*h).kind == KIND_OBJECT && (*h).b & HOST != 0 {
            host_empty(h as *mut Object);
        }
    }
}

/// What a collection did.
#[derive(Clone, Copy, Debug, Default)]
pub struct Collected {
    /// The cells that can hold references, before.
    pub cells: usize,
    /// How many of them were garbage, and are freed.
    pub freed: usize,
    /// The freed contexts nothing was left of: their prototypes are among the freed.
    pub contexts: usize,
    /// The modules of freed contexts no closure was left of: their code is dropped.
    pub modules: usize,
    /// The shapes freed with those contexts (of every prototype that is gone).
    pub shapes: usize,
}

/// The prototype an object reaches through its shape without a count: one of a realm's
/// (`Shape::counted` false). No count stands for this reference, so step 1 has nothing to take
/// off; it is followed in step 2 so that a freed context's prototypes are known to be in use.
unsafe fn uncounted_proto(h: *mut Header) -> Option<*mut Header> {
    unsafe {
        if matches!((*h).kind, KIND_CELL | KIND_ACCESSOR) {
            return None;
        }
        let shape = &*(*(h as *mut Object)).obj.shape;
        (!shape.counted && !shape.proto.is_null()).then_some(shape.proto as *mut Header)
    }
}

/// Step 2 from the cells in `work`: each is alive, and so is all it reaches.
unsafe fn reach(work: &mut Vec<*mut Header>) {
    unsafe {
        while let Some(h) = work.pop() {
            children(h, &mut |c| {
                (*c).rc = (*c).rc.wrapping_add(1);
                if (*c).rc & MARK == 0 {
                    (*c).rc |= MARK;
                    work.push(c);
                }
            });
            if let Some(p) = uncounted_proto(h)
                && (*p).rc & MARK == 0
            {
                (*p).rc |= MARK;
                work.push(p);
            }
        }
    }
}

/// Collects: see the module comment. Nothing of the heap is being built or freed when it is
/// called (`Vm::collect` is where that is known).
pub(crate) unsafe fn collect(vm: &mut crate::vm::Vm) -> Collected {
    unsafe {
        let mut all: Vec<*mut Header> = Vec::new();
        rt::cells(|h| {
            if holds((*h).kind) {
                all.push(h);
            }
        });
        // The contexts the host has freed: what their state still holds (a count on each of
        // their prototypes) is not a reference from outside, if nothing else is left of them.
        let mut freed = vm.freed_contexts();

        // 1. What the heap holds of each cell is taken off its count.
        for &h in &all {
            children(h, &mut |c| (*c).rc = (*c).rc.wrapping_sub(1));
        }
        for (_, state) in &freed {
            for p in (**state).owned() {
                let h = p.ptr::<Header>() as *mut Header;
                (*h).rc = (*h).rc.wrapping_sub(1);
            }
        }

        // 2. A count left is a reference from outside: the cell is alive, with all it reaches.
        let mut work: Vec<*mut Header> = Vec::new();
        for &h in &all {
            if (*h).rc != 0 {
                (*h).rc |= MARK;
                work.push(h);
            }
        }
        reach(&mut work);
        // A freed context one of whose prototypes was reached is still in use: its state's counts
        // are references again, and all its prototypes alive, which can reach another freed
        // context's in turn.
        loop {
            let used: Vec<usize> = (0..freed.len()).filter(|i| (*freed[*i].1).owned().iter().any(|p| (*p.ptr::<Header>()).rc & MARK != 0)).collect();
            if used.is_empty() {
                break;
            }
            for i in used.into_iter().rev() {
                let (_, state) = freed.swap_remove(i);
                for p in (*state).owned() {
                    let h = p.ptr::<Header>() as *mut Header;
                    (*h).rc = (*h).rc.wrapping_add(1);
                    if (*h).rc & MARK == 0 {
                        (*h).rc |= MARK;
                        work.push(h);
                    }
                }
            }
            reach(&mut work);
        }
        // The code of a freed context's module is in use while a closure of it is alive.
        let mut modules = vm.freed_modules();
        if !modules.is_empty() {
            for &h in &all {
                if (*h).kind == KIND_CLOSURE && (*h).rc & MARK != 0 {
                    let proto = (*(h as *mut Closure)).proto as usize;
                    modules.retain(|(_, range)| !range.contains(&proto));
                }
            }
        }

        // 3. The rest is garbage. Its counts become true again (what dead cells hold of each
        // other and of live ones, what a dead context's state holds), the marks go, and the dead
        // are taken apart.
        let mut dead: Vec<*mut Header> = Vec::new();
        for &h in &all {
            if (*h).rc & MARK == 0 {
                dead.push(h);
            } else {
                (*h).rc &= !MARK;
            }
        }
        for &h in &dead {
            children(h, &mut |c| (*c).rc = (*c).rc.wrapping_add(1));
        }
        let mut released: Vec<Value> = Vec::new();
        for (id, state) in &freed {
            for p in (**state).owned() {
                let h = p.ptr::<Header>() as *mut Header;
                (*h).rc = (*h).rc.wrapping_add(1);
            }
            // The context is gone: its state gives up the prototypes, which are among the dead.
            released.extend((**state).take_owned());
            vm.contexts[*id as usize].reclaimed = true;
        }
        // Pinned, so that none is freed while another is emptied.
        for &h in &dead {
            (*h).rc += 1;
        }
        for &h in &dead {
            empty(h);
        }
        for p in released {
            decref(p);
        }
        for &h in &dead {
            decref(cell_value(h));
        }
        // A prototype of a dead context may get its address back as another object: what a cache
        // proved by reading past a receiver's shape is void (`shape.rs`, "The prototype epoch").
        if !freed.is_empty() {
            crate::shape::bump_proto_epoch();
        }
        // A module the JIT compiled a function of into another's code stays (`JIT_FORGET`).
        if let Some(forget) = crate::vm::JIT_FORGET {
            modules.retain(|(_, range)| forget(Some(range.clone())));
        }
        // No closure of these modules is left, alive or dead.
        let gone = modules.len();
        vm.drop_modules(modules.into_iter().map(|(i, _)| i).collect());
        // With a context go the shapes of its objects: of every prototype that is gone. Only
        // then, since the caches that know shapes by address are emptied with it, which every
        // function then pays for once.
        let mut shapes = 0;
        if !freed.is_empty() {
            let gone: std::collections::HashSet<usize> = dead.iter().map(|h| *h as usize).collect();
            let alive: std::collections::HashSet<usize> = all.iter().map(|h| *h as usize).filter(|h| !gone.contains(h)).collect();
            shapes = crate::shape::free_dead_roots(|p| alive.contains(&(p as usize)));
            vm.forget_shapes();
        }
        Collected { cells: all.len(), freed: dead.len(), contexts: freed.len(), modules: gone, shapes }
    }
}

/// The heap size, in pages (64 KB each), at which the first collection of its own runs.
pub(crate) const FIRST_PAGES: usize = 64;

impl crate::vm::Vm {
    /// Frees the objects that only keep each other alive (the module comment says how).
    pub fn collect(&mut self) -> Collected {
        crate::vm::check_broken();
        assert!(!crate::object::freeing(), "a collection while a cell is being freed");
        let c = unsafe { collect(self) };
        self.arm_collection();
        c
    }

    /// When the VM collects by itself (`collect_if_grown`): `None` never, `Some(0)` by its own
    /// rule (the heap grown by half since the last collection, by a megabyte at least; the
    /// first at `FIRST_PAGES`), `Some(bytes)` once the heap has grown by that many bytes past
    /// what the last collection left. Set, it counts from the heap's size now. A host that collects
    /// at its own moments (between frames) turns it off or gives it room, so that a collection
    /// of the VM's own does not land in the middle of its work.
    pub fn set_auto_collect(&mut self, headroom: Option<usize>) {
        self.auto_collect = headroom.map(|b| b.div_ceil(rt::PAGE));
        self.arm_collection();
    }

    /// The heap's size in bytes: the pages it has taken (64 KB each), which it keeps.
    pub fn heap_bytes(&self) -> usize {
        rt::pages() * rt::PAGE
    }

    /// Sets the heap size of the next collection of the VM's own (`set_auto_collect`).
    fn arm_collection(&mut self) {
        let pages = rt::pages();
        self.collect_at = match self.auto_collect {
            None => usize::MAX,
            Some(0) => pages + (pages / 2).max(16),
            Some(n) => pages + n,
        };
    }

    /// Collects when the heap has outgrown the size the last collection left it room for. Asked
    /// where the host enters the VM with no JS running (`Vm::enter`, a job): the one place a
    /// collection of the VM's own runs, since a call from the host is the one event every
    /// program on a host has regularly. Freed cells are reused before the heap grows, so a
    /// program whose garbage is all freed by counts never comes here.
    #[inline(always)]
    pub(crate) fn collect_if_grown(&mut self) {
        #[cfg(feature = "profile")]
        crate::profile::tick();
        #[cfg(feature = "profile")]
        crate::profile::sample_tick(self);
        if rt::pages() >= self.collect_at && !crate::object::freeing() {
            #[cfg(feature = "profile")]
            crate::profile::tagged(crate::profile::T_GC, || self.collect());
            #[cfg(not(feature = "profile"))]
            self.collect();
        }
    }
}

/// The stress test of the `stats` build: with `TSUN_GC_STRESS=n` in the environment, every n-th
/// call of a native function collects first. A native call is where the collector claims to
/// be safe, so a run of the test net this way is the check of that claim: a cell freed that
/// something still used shows as a wrong result or a crash, a count left wrong as a leak.
#[cfg(feature = "stats")]
pub(crate) unsafe fn stress(vm: *mut crate::vm::Vm) {
    static EVERY: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    static CALLS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
    let every = *EVERY.get_or_init(|| std::env::var("TSUN_GC_STRESS").ok().and_then(|s| s.parse().ok()).unwrap_or(0));
    if every != 0 && CALLS.fetch_add(1, core::sync::atomic::Ordering::Relaxed) % every == 0 && !crate::object::freeing() {
        unsafe { (*vm).collect() };
    }
}

/// A cell as the value `decref` takes (its tag does not matter to it).
#[inline(always)]
fn cell_value(h: *mut Header) -> Value {
    Value::cell(h as *const Header)
}
