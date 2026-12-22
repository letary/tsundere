//! Shapes: the property layout shared by every object built the same way.
//!
//! A shape is a node in a transition tree: the root is "no properties", a child adds one name.
//! It also carries the prototype and the number of slots stored inside the object, so a single
//! pointer compare proves both where a property lives and where the prototype chain goes.
//!
//! Shapes are never freed in the prototype.
//!
//! A property is a writable, enumerable, configurable data property unless its slot's flags say
//! otherwise (`ACCESSOR`: the slot holds an `object::Accessor`, the getter / setter pair;
//! `HIDDEN`: not enumerable, as class methods and the `prototype` / `constructor` the engine
//! makes are; `READONLY`: not writable, a class's `prototype`; `FIXED`: not configurable, a
//! function's `prototype`). The flags are part of the shape, so an inline cache, which proves a
//! shape, also proves that the slot it reads is a data property: a lookup caches only data slots,
//! and a shape with an accessor somewhere (`has_accessor`) is the one test a slow path that found
//! a slot pays before it reads it. A shape with a read-only slot somewhere (`has_readonly`)
//! proves no cached write. Whether a property can be added is the shape's too (`extensible`:
//! "Closed objects").
//!
//! The empty shapes (roots) are keyed by prototype, inline capacity and kind: a function's
//! properties grow from roots of their own (`function_root`), so no inline cache proved on a plain
//! object ever matches a function, whose fields are not inline slots. A root is `counted` when its
//! prototype is not one of the realm's (a class's prototype, a function's `prototype`): every
//! object of its shapes then holds a count on the prototype (taken when the object is made,
//! released when it is freed: `object::free_one`), since nothing else keeps such a prototype alive.
//! The realm's prototypes are kept by statics until the VM is dropped (`realm.rs`) and are not
//! counted, which leaves arrays, errors and literals as they were.
//!
//! # The prototype epoch
//!
//! A shape proves what its object has, and which object its prototype is, but not what that
//! prototype has. A cache that reads past the receiver (a method found up the chain, an add that
//! met no setter there) is proved under the runtime's `proto_epoch` as well, which moves whenever
//! such a proof could break:
//!
//! - An object that is a prototype of some shape has a shape of the `is_proto` lineage: `root`,
//!   the one place a shape gets its prototype, moves the object there (`mark_prototype`), and so
//!   does `func::new_this`, which keeps a root of its own. Becoming a prototype moves the epoch:
//!   a root is found by its prototype's address, so a new prototype at the address of a dead one
//!   gets the dead one's shapes, and what was proved for them is void.
//! - Every change of the shape of an `is_proto` object moves the epoch (`property::reshape`: an
//!   add, a delete, a property redefined). A cached add is never proved for such an object, so
//!   the one fast path that changes a shape (`SetPropAdd`) never meets a prototype.
//!
//! Between two moves, then, no object on any prototype chain changed its layout, and the chain
//! under a given receiver shape is the same objects (each holds a count on the next). The epoch
//! stops at `u32::MAX`, where nothing more is proved under it (`epoch_for_cache`).
//!
//! # Closed objects
//!
//! `Object.preventExtensions`, `seal` and `freeze` close an object (`Integrity`): a tree shape
//! moves to a transition of its own (`restrict`, keyed apart from the adds and the changes of
//! one slot's flags), the same keys with each slot's flags made `FIXED` (sealed) and `READONLY`
//! (frozen, for data), and `extensible` false; a dictionary shape changes in place
//! (`dict_restrict`). Every other transition keeps `extensible` (`child_with`, `reflag`, and
//! `replay`, which `without`, `mark_prototype`, `with_proto` and `rebased` grow a shape with),
//! and a closed tree shape gets children only for an internal key (a `WeakMap`'s entry on a
//! frozen key: no program sees it), whose flags closing leaves alone (`Integrity::flags`).
//!
//! What a closed object could be proved wrongly by, and what prevents it:
//!
//! - An own write cached on the open shape (`SetPropOwn` / `SetPropExtra`, the shared cache's
//!   `SET_INLINE` / `SET_EXTRA`): the closed object has another shape, which the guard does not
//!   match; a write is never cached for a shape with a read-only slot (`has_readonly`), so the
//!   frozen shape caches none.
//! - A cached add (`SetPropAdd`, `SET_ADD`): its guard is the shape it adds to (the child's
//!   `parent`), which an add is cached for only when it is extensible (`props::set_prop_slow`).
//!   A closed object's shape is never that shape: an object is closed by moving to another
//!   (tree) shape, and no add is cached for a closed one, nor for a dictionary.
//! - A cached add through a prototype chain whose objects later get a read-only property, or a
//!   setter, of that name (a prototype frozen, `defineProperty` on it): the add is proved by
//!   `chain_blocks_add` (no accessor and no read-only property first up the chain) under the
//!   epoch, and every such change of a prototype is a change of its shape, which moves the
//!   epoch (`property::reshape`, `dict_changed`).
//! - Reads: a frozen object keeps its values and its layout, so its shape is cached as any.
//!
//! `obj-closed-caches` exercises each, at a site's own cache and at the shared one.
//!
//! # Prototypes changed
//!
//! `Object.setPrototypeOf` moves an object to the same layout over the root of the new prototype
//! (`rebased`: the same kind, inline capacity and lineage; counted when the new prototype is not
//! one of the realm's), and a dictionary shape's prototype changes in place (`dict_rebase`). A
//! count the old shape held on the old prototype is given back and the new one counted
//! (`closing::set_prototype`), so the chain under any shape is still held. Every cache keyed
//! by the old shape stops matching by construction: the object's shape is another one, and a
//! shape's prototype never changes (a tree shape is immutable; a dictionary proves nothing). An
//! object whose prototype changes and that is itself a prototype changes its shape, which moves
//! the epoch, so what was proved through it for other receivers is void too; and the new
//! prototype becomes one (`root`), which moves it if it was not.
//!
//! # Dictionary shapes
//!
//! Past `DICT_LIMIT` properties an object has a shape of its own, changed in place, which no
//! cache is ever proved by: `shape/dict.rs`.
//!
//! # Typed layouts
//!
//! A class's layout (`layout`; docs/objects.md, "Class layouts") is the shape `new` gives its
//! instances: its fields as their first keys, in inline slots. When some field is declared a
//! number (`f64` / `i32`), the layout is a transition of its own from the shape the same keys
//! arrive at, which carries `kinds`: what each slot holds, a double (`F64`), an int32 (`I32`) or
//! any value (`Dyn`), from the moment the object is made (`structs.rs` keeps every store to a
//! number's slot so). It is a shape of the tree of the class's prototype, so the class's instances
//! share it and the shapes are freed with the rest of that tree. A layout whose every field is a
//! number keeps its objects' free list (`free_list`): such an object holds no reference but its
//! count on the prototype, and its free gives the cell back with no more (`object::free_numbers`).
//!
//! An object literal whose type declares properties `f64` / `i32` (docs/objects.md, "Literal
//! layouts") has the same: its keys in the literal's order, with the kinds its type gives them,
//! the typed layout grown from the root of plain objects (`literal_shape`, not counted), which
//! `NewObj` makes it with. Its keys are its own from its creation in JS too, so nothing up its
//! prototype chain bears on the layout: it is the module's, made once (`with_proto` moves it into
//! the tree of the realm's `Object.prototype` when the module is loaded), with no epoch.
//!
//! An internal key added (a private name, a `WeakMap`'s entry: no program sees it) keeps the
//! kinds, the key's slot past the fields'. No other transition passes them on: every other change
//! of such an object's shape (a property added or deleted, an accessor or a read-only field made
//! of a field, `freeze`, a new prototype, the object made a prototype) leaves it an ordinary
//! object of the same keys, its slots still what they held, which no guard of a typed field
//! matches any more.
//!
//! What holds only today:
//! - A child copies its parent's key list, so a chain of n keys holds O(n^2) keys, up to
//!   `DICT_LIMIT` keys a chain. Shapes
//!   are never freed: a program that makes many small objects with keys of its own invention (a
//!   few computed keys each, different every time) grows the tree without bound.
//! - Bytecode embeds shape pointers (`NewObj`'s literal shape, the inline caches) and atom ids,
//!   which are only meaningful in this process: bytecode cannot be saved or compiled ahead of time
//!   as it is (it would need a relocation of both).
//! - A shape keeps the address of its prototype after that prototype is freed (shapes are never
//!   freed): harmless, since no live object has the shape any more, and a new prototype at the
//!   same address gets the same root, whose layouts are as valid for it.

use crate::object::Obj;
use crate::rt::rt;
use crate::vm::Ty;
use std::collections::HashMap;

mod dict;
mod table;

pub(crate) use table::AtomHash;
use table::Transitions;

/// The slot holds an accessor pair (`object::Accessor`), not a value.
pub const ACCESSOR: u8 = 1;
/// The property is not enumerable (object spread skips it).
pub const HIDDEN: u8 = 2;
/// The data property cannot be written (a class's `prototype`): a write raises a TypeError.
pub const READONLY: u8 = 4;
/// The property is not configurable: it cannot be deleted, and redefined only as JS lets a
/// non-configurable property be (`descriptor.rs`).
pub const FIXED: u8 = 8;

/// How far an object is closed to change: what `Object.preventExtensions`, `seal` and `freeze`
/// make of it (a shape's `extensible`, its slots' flags).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Integrity {
    /// No property can be added.
    NoAdds,
    /// No property can be added, deleted or reconfigured: every one is `FIXED`.
    Sealed,
    /// Sealed, and no data property can be written: every one is also `READONLY`.
    Frozen,
}

impl Integrity {
    /// The flags of the slot of `key` (with `flags`) once its object is closed to this level. An
    /// internal key's (`rt::is_internal_key`) stay as they are: it is no property a program
    /// sees, and the builtin that keeps its state there goes on writing it (a `WeakMap` entry on
    /// a frozen key).
    pub(crate) fn flags(self, key: u32, flags: u8) -> u8 {
        if key == TOMBSTONE || crate::rt::is_internal_key(key) {
            return flags;
        }
        match self {
            Integrity::NoAdds => flags,
            Integrity::Sealed => flags | FIXED,
            Integrity::Frozen if flags & ACCESSOR != 0 => flags | FIXED,
            Integrity::Frozen => flags | FIXED | READONLY,
        }
    }
}

/// What the objects of a root's shapes are: plain objects, or functions (whose properties all
/// live in the overflow array: `inline_cap` 0).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum RootKind {
    Object,
    Function,
    /// The one shape of proxies (`rt::proxy_shape`).
    Proxy,
}

pub struct Shape {
    /// Counted by every object of the shape when `counted`; else one of the realm's (see above).
    pub(crate) proto: *mut Obj,
    /// Slots stored in the object itself; properties past it live in the overflow array.
    pub(crate) inline_cap: u32,
    /// Property names in slot order.
    pub(crate) keys: Vec<u32>,
    /// Each slot's flags (`ACCESSOR`, `HIDDEN`); empty while every property is a plain one.
    flags: Vec<u8>,
    /// Some slot is an accessor.
    pub(crate) has_accessor: bool,
    /// Some slot is read-only: a cached write must not be proved for this shape.
    pub(crate) has_readonly: bool,
    /// The objects of this shape hold a count on `proto`.
    pub(crate) counted: bool,
    /// The objects of this shape are prototypes ("The prototype epoch").
    pub(crate) is_proto: bool,
    /// A property can be added (`property::add`): false after `Object.preventExtensions`,
    /// `seal` or `freeze` ("Closed objects").
    pub(crate) extensible: bool,
    /// What the objects of this shape are (the root's key).
    kind: RootKind,
    /// The empty shape this one grew from (a delete rebuilds from it).
    root: *mut Shape,
    /// The shape this one adds a property to (null for a root and a changed flag): what a cached
    /// add checks the receiver against (`SetPropAdd`).
    pub(crate) parent: *mut Shape,
    /// Keyed by `transition_key`.
    transitions: Transitions,
    table: Option<HashMap<u32, u32, AtomHash>>,
    /// A shape of one object, changed in place ("Dictionary shapes"); it always has a `table`.
    pub(crate) dict: bool,
    /// How many of a dictionary shape's `keys` are `TOMBSTONE`.
    pub(crate) holes: u32,
    /// A dictionary shape's state, by a number no other state of any shape ever has (`next_stamp`):
    /// new when the shape is made and at every change in place. What the one cache a dictionary
    /// shape may prove is keyed by, the global object's (`interp::base::get_global`): an address
    /// would not do (see `dict.rs`). 0 for a tree shape.
    pub(crate) stamp: u64,
    /// A typed layout's slot kinds, one for each of its fields ("Typed layouts"); `None` for every
    /// other shape.
    pub(crate) kinds: Option<Box<[Ty]>>,
    /// `kinds` is some: what compiled code reads to tell a typed layout from every other shape
    /// without a call (crates/jit: a typed field's read or write on another shape misses).
    pub(crate) typed: bool,
    /// The free list of its objects' size class when freeing one of them is giving the cell back
    /// and nothing else (a typed layout of numbers alone: `numbers_free_list`); null for every
    /// other shape.
    pub(crate) free_list: *mut *mut u8,
}

const LINEAR_LIMIT: usize = 8;

/// A number for a dictionary shape's state (`Shape::stamp`): never given twice, and with the top
/// bit set, which no address has (a tree shape's address stands where a stamp does in
/// `Vm::global_hits`).
pub(crate) fn next_stamp() -> u64 {
    static NEXT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, core::sync::atomic::Ordering::Relaxed) | 1 << 63
}

/// The number of properties at which the next add makes an object's shape a dictionary. Below
/// it an object is taken for a record (its shape shared, its sites cached), at it for a table.
/// 64 is above what a class instance or a literal of the SDK has, and keeps a tree chain's
/// copied key lists under 9 KB.
pub(crate) const DICT_LIMIT: usize = 64;

/// The key of a deleted slot of a dictionary shape: no atom (`string::NO_ATOM`).
pub(crate) const TOMBSTONE: u32 = u32::MAX;

/// A transition: adding `atom` with `flags`, or (`REFLAG`) changing the flags of slot `atom`.
fn transition_key(atom: u32, flags: u8, reflag: bool) -> u64 {
    atom as u64 | (flags as u64) << 32 | (reflag as u64) << 40
}

impl Shape {
    /// A shape of the tree of `root`, or (`root` null) a root of `kind` and `is_proto`.
    #[allow(clippy::too_many_arguments)]
    fn new(
        proto: *mut Obj,
        inline_cap: u32,
        keys: Vec<u32>,
        flags: Vec<u8>,
        counted: bool,
        root: *mut Shape,
        kind: RootKind,
        is_proto: bool,
    ) -> *mut Shape {
        let table = (keys.len() > LINEAR_LIMIT).then(|| keys.iter().enumerate().map(|(i, k)| (*k, i as u32)).collect());
        let has_accessor = flags.iter().any(|f| f & ACCESSOR != 0);
        let has_readonly = flags.iter().any(|f| f & READONLY != 0);
        if has_accessor || has_readonly {
            unsafe { (*rt()).accessors = true };
        }
        let s = Box::into_raw(Box::new(Shape {
            proto,
            inline_cap,
            keys,
            flags,
            has_accessor,
            has_readonly,
            counted,
            is_proto,
            extensible: true,
            kind,
            root,
            parent: core::ptr::null_mut(),
            transitions: Transitions::default(),
            table,
            dict: false,
            holes: 0,
            stamp: 0,
            kinds: None,
            typed: false,
            free_list: core::ptr::null_mut(),
        }));
        if root.is_null() {
            unsafe { (*s).root = s };
        }
        s
    }

    /// The slot of a property, if this shape has it.
    #[inline]
    pub fn find(&self, atom: u32) -> Option<usize> {
        match &self.table {
            Some(t) => t.get(&atom).map(|i| *i as usize),
            None => self.keys.iter().position(|k| *k == atom),
        }
    }

    /// `has_accessor` and `has_readonly` as the flags now are.
    fn reflags(&mut self) {
        self.has_accessor = self.flags.iter().any(|f| f & ACCESSOR != 0);
        self.has_readonly = self.flags.iter().any(|f| f & READONLY != 0);
        if self.has_accessor || self.has_readonly {
            unsafe { (*rt()).accessors = true };
        }
    }

    /// The flags of a slot.
    #[inline]
    pub(crate) fn flag(&self, slot: usize) -> u8 {
        self.flags.get(slot).copied().unwrap_or(0)
    }

    /// Whether the slot holds an accessor pair. Cheap for a shape without any (`has_accessor`).
    #[inline(always)]
    pub(crate) fn is_accessor(&self, slot: usize) -> bool {
        self.has_accessor && self.flag(slot) & ACCESSOR != 0
    }

    /// The shape after adding `atom` as a plain data property. A new child copies the key list
    /// (see above: no dictionary mode yet).
    ///
    /// # Safety
    ///
    /// `this` is a live shape.
    pub(crate) unsafe fn child(this: *mut Shape, atom: u32) -> *mut Shape {
        unsafe { Shape::child_with(this, atom, 0) }
    }

    /// The shape after adding `atom` with `flags`.
    ///
    /// # Safety
    ///
    /// `this` is a live shape.
    pub(crate) unsafe fn child_with(this: *mut Shape, atom: u32, flags: u8) -> *mut Shape {
        unsafe {
            debug_assert!(!(*this).dict, "a dictionary shape is changed in place");
            // A closed object gains only what no program sees ("Closed objects").
            debug_assert!((*this).extensible || crate::rt::is_internal_key(atom), "an add to a closed object");
            let key = transition_key(atom, flags, false);
            if let Some(s) = (*this).transitions.get(key) {
                return s;
            }
            let mut keys = (*this).keys.clone();
            keys.push(atom);
            let mut fl = (*this).flags.clone();
            if flags != 0 || !fl.is_empty() {
                fl.resize(keys.len() - 1, 0);
                fl.push(flags);
            }
            let s = Shape::new((*this).proto, (*this).inline_cap, keys, fl, (*this).counted, (*this).root, (*this).kind, (*this).is_proto);
            (*s).parent = this;
            (*s).extensible = (*this).extensible;
            // A typed layout's object that takes an internal key (a private name, a `WeakMap`'s
            // entry) keeps its fields' kinds: the key is past them ("Typed layouts"). Any other
            // add leaves it an ordinary object.
            if crate::rt::is_internal_key(atom) {
                (*s).kinds = (*this).kinds.clone();
                (*s).typed = (*s).kinds.is_some();
            }
            (*this).transitions.insert(key, s);
            s
        }
    }

    /// Whether a write of `atom` to an object of this shape, which has no own `atom`, is not an
    /// add: the first property of that name up its chain is an accessor (its setter runs) or a
    /// read-only data property (the write is a TypeError). A cached add is proved by the answer
    /// "no", under the prototype epoch.
    ///
    /// # Safety
    ///
    /// `this` is a live shape whose prototypes are alive.
    pub(crate) unsafe fn chain_blocks_add(this: *const Shape, atom: u32) -> bool {
        unsafe {
            let mut p = (*this).proto;
            while !p.is_null() {
                let s = (*p).shape;
                if let Some(slot) = (*s).find(atom) {
                    return (*s).flag(slot) & (ACCESSOR | READONLY) != 0;
                }
                p = (*s).proto;
            }
            false
        }
    }

    /// The same layout with the flags of `slot` changed (a data property redefined as an accessor,
    /// or the reverse).
    ///
    /// # Safety
    ///
    /// `this` is a live shape with a slot `slot`.
    pub(crate) unsafe fn reflag(this: *mut Shape, slot: usize, flags: u8) -> *mut Shape {
        unsafe {
            let key = transition_key(slot as u32, flags, true);
            if let Some(s) = (*this).transitions.get(key) {
                return s;
            }
            let mut fl = (*this).flags.clone();
            fl.resize((*this).keys.len(), 0);
            fl[slot] = flags;
            let s = Shape::new(
                (*this).proto,
                (*this).inline_cap,
                (*this).keys.clone(),
                fl,
                (*this).counted,
                (*this).root,
                (*this).kind,
                (*this).is_proto,
            );
            (*s).extensible = (*this).extensible;
            (*this).transitions.insert(key, s);
            s
        }
    }

    /// The same layout closed to `level` ("Closed objects"): not extensible, and each slot's
    /// flags as `Integrity::flags` makes them. `this` itself when that changes nothing.
    ///
    /// # Safety
    ///
    /// `this` is a live tree shape.
    pub(crate) unsafe fn restrict(this: *mut Shape, level: Integrity) -> *mut Shape {
        unsafe {
            debug_assert!(!(*this).dict, "a dictionary shape is changed in place");
            let n = (*this).keys.len();
            let keys = &(*this).keys;
            let fl: Vec<u8> = (0..n).map(|i| level.flags(keys[i], (*this).flag(i))).collect();
            if !(*this).extensible && (0..n).all(|i| fl[i] == (*this).flag(i)) {
                return this;
            }
            let key = 1 << 41 | level as u64;
            if let Some(s) = (*this).transitions.get(key) {
                return s;
            }
            let fl = if fl.iter().all(|f| *f == 0) { Vec::new() } else { fl };
            let s = Shape::new(
                (*this).proto,
                (*this).inline_cap,
                (*this).keys.clone(),
                fl,
                (*this).counted,
                (*this).root,
                (*this).kind,
                (*this).is_proto,
            );
            (*s).extensible = false;
            (*this).transitions.insert(key, s);
            s
        }
    }

    /// The shape without the property in `slot`: the same root, the other properties added again
    /// in their order (`delete`). The slots after `slot` move down by one.
    ///
    /// # Safety
    ///
    /// `this` is a live shape with a slot `slot`.
    pub(crate) unsafe fn without(this: *mut Shape, slot: usize) -> *mut Shape {
        unsafe { replay((*this).root, this, slot) }
    }
}

/// The shape grown from the root `root` with the keys and flags of `this` (a tree shape) but
/// the one in slot `skip` (none: `usize::MAX`), in their order, closed as `this` is.
///
/// # Safety
///
/// Both are live shapes; `root` is a root.
unsafe fn replay(root: *mut Shape, this: *const Shape, skip: usize) -> *mut Shape {
    unsafe {
        let mut s = root;
        for (i, k) in (*this).keys.iter().enumerate() {
            if i != skip {
                s = Shape::child_with(s, *k, (*this).flag(i));
            }
        }
        if !(*this).extensible { Shape::restrict(s, Integrity::NoAdds) } else { s }
    }
}

/// The layout of `this` (a tree shape) over the root of its kind and inline capacity whose
/// prototype is `proto` (null: none), counted or not, in the lineage `this` is in:
/// `Object.setPrototypeOf`. `proto` becomes a prototype, if it was not one.
///
/// # Safety
///
/// `this` is a live tree shape.
pub(crate) unsafe fn rebased(this: *const Shape, proto: *mut Obj, counted: bool) -> *mut Shape {
    unsafe { replay(root_in(proto, (*this).inline_cap, (*this).kind, counted, (*this).is_proto), this, usize::MAX) }
}

/// The same keys and flags as `shape` (a root's descendant), over the root of plain objects with
/// prototype `proto` (not counted) and the same inline capacity: an object literal's shape in the
/// realm that runs it (`Proto::literals_in_realm`). A typed literal's (`literal_shape` with a
/// number's slot) is the typed layout of the same keys and kinds there.
///
/// # Safety
///
/// `shape` is a live shape.
pub(crate) unsafe fn with_proto(shape: *mut Shape, proto: *mut Obj) -> *mut Shape {
    unsafe {
        if (*shape).proto == proto {
            return shape;
        }
        let root = root_shape(proto, (*shape).inline_cap);
        match (*shape).kinds.as_deref() {
            Some(kinds) => {
                let fields: Vec<(u32, Ty)> = (*shape).keys.iter().copied().zip(kinds.iter().copied()).collect();
                layout_from(root, &fields)
            }
            None => replay(root, shape, usize::MAX),
        }
    }
}

/// Frees the shapes no object can have any more: every root whose prototype is an address at
/// which `alive` finds no object, with all that grew from it. Returns how many shapes went.
///
/// A shape is reached from the objects that have it, from its parent's transitions and the
/// root table, and from what caches it: the inline caches in the bytecode, the shared cache,
/// a constructor's instance shape. The objects are gone when the prototype is: an object of a
/// shape holds its prototype, by a count (`counted`) or, for a realm's, by the collector's
/// following the shape (`gc.rs`). The tree is unlinked here. The caches are the caller's to
/// empty (`Vm::forget_shapes`) before anything runs: a freed shape's address can be a new
/// shape's.
///
/// # Safety
///
/// `alive(p)` is true for every prototype some live object's shape names; no JS runs between
/// this and the emptying of the caches.
pub(crate) unsafe fn free_dead_roots(alive: impl Fn(*mut Obj) -> bool) -> usize {
    unsafe {
        let Some(roots) = (*rt()).roots.as_mut() else { return 0 };
        let dead: Vec<_> = roots.iter().filter(|(k, _)| k.0 != 0 && !alive(k.0 as *mut Obj)).map(|(k, s)| (*k, *s)).collect();
        let mut seen = std::collections::HashSet::new();
        let mut work: Vec<*mut Shape> = Vec::new();
        for (key, root) in dead {
            roots.remove(&key);
            work.push(root);
        }
        let mut freed = 0;
        while let Some(s) = work.pop() {
            if !seen.insert(s as usize) {
                continue;
            }
            work.extend((*s).transitions.all());
            drop(Box::from_raw(s));
            freed += 1;
        }
        if freed > 0 {
            SHAPES_FREED += 1;
        }
        freed
    }
}

/// How many times `free_dead_roots` freed shapes: a shape's address kept from before the count
/// moved may name a freed shape, or a new one at a freed one's address (`native::ShapeHint`).
pub(crate) static mut SHAPES_FREED: u64 = 0;

/// The layout of a class's instances whose prototype is `proto` (counted), with `cap` inline
/// slots (at least as many as the fields): its fields (atom and kind, in slot order) as data
/// properties in inline slots ("Typed layouts"): the shape the same definitions arrive at, or,
/// when some field is a number's, a transition of its own from it with its kinds (the same keys,
/// flags and extensibility). The same shape for the same arguments.
pub(crate) fn layout(proto: *mut Obj, cap: u32, fields: &[(u32, Ty)]) -> *mut Shape {
    unsafe { layout_from(root(proto, cap, RootKind::Object, true), fields) }
}

/// `layout`, grown from the root `root`: a class's prototype's (counted), or the root of an object
/// literal's (not counted: `literal_shape`, `with_proto`).
///
/// # Safety
///
/// `root` is a live root of plain objects with at least as many inline slots as `fields`.
unsafe fn layout_from(root: *mut Shape, fields: &[(u32, Ty)]) -> *mut Shape {
    debug_assert!(fields.len() <= unsafe { (*root).inline_cap } as usize);
    debug_assert!(fields.len() <= crate::func::MAX_LAYOUT_FIELDS || fields.iter().all(|f| f.1 == Ty::Dyn));
    unsafe {
        let mut s = root;
        for (atom, _) in fields {
            s = Shape::child_with(s, *atom, 0);
        }
        if fields.iter().all(|f| f.1 == Ty::Dyn) {
            return s;
        }
        // Keyed apart from the adds (an atom), a changed flag and closing (none of which sets the
        // top bit), and by the kinds: a new prototype at a dead one's address finds the dead one's
        // tree (`root`), whose class may have had fields of these names and other kinds. The kinds
        // are folded into the key's 62 bits, three to a field, which is exact up to 39 fields and
        // a hash past them: a key that is taken by a layout of other kinds moves on to the next.
        // (Bit 62 is never set: it once told a closed layout.)
        let mut kinds = fields.iter().rev().fold(0u64, |b, f| {
            b.wrapping_mul(3).wrapping_add(match f.1 {
                Ty::Dyn => 0,
                Ty::F64 => 1,
                Ty::I32 => 2,
            })
        });
        let key = loop {
            let key = 1 << 63 | (kinds & ((1 << 62) - 1));
            match (*s).transitions.get(key) {
                Some(t) if (*t).kinds.as_deref().is_some_and(|k| k.iter().eq(fields.iter().map(|f| &f.1))) => return t,
                Some(_) => kinds = kinds.wrapping_add(1),
                None => break key,
            }
        };
        let t = Shape::new((*s).proto, (*s).inline_cap, (*s).keys.clone(), (*s).flags.clone(), (*s).counted, (*s).root, (*s).kind, (*s).is_proto);
        (*t).kinds = Some(fields.iter().map(|f| f.1).collect());
        (*t).typed = true;
        (*t).free_list = numbers_free_list(&*t);
        (*s).transitions.insert(key, t);
        t
    }
}

/// `Shape::free_list` of a typed layout `s`: its objects' free list when each of its keys is a
/// field of a number's kind in an inline slot and its cell is of the size classes. Such an object
/// holds no reference but the one its shape may count on its prototype: every slot `free_one`
/// releases holds a number for as long as the object has the shape ("Typed layouts"), and none is
/// in an overflow array. An internal key added (a private name, a `WeakMap`'s entry) is a key
/// past the kinds, which the shape that has it does not pass this on to (`child_with`).
fn numbers_free_list(s: &Shape) -> *mut *mut u8 {
    let size = crate::object::OBJECT_HEAD + 8 * s.inline_cap as usize;
    let numbers = s.kinds.as_deref().is_some_and(|k| k.len() == s.keys.len() && k.iter().all(|t| *t != Ty::Dyn));
    if numbers && s.kind == RootKind::Object && !s.dict && s.keys.len() <= s.inline_cap as usize && size <= crate::rt::MAX_SMALL {
        crate::rt::free_head(size)
    } else {
        core::ptr::null_mut()
    }
}

/// The empty shape of plain objects with this prototype (not counted) and inline capacity.
pub(crate) fn root_shape(proto: *mut Obj, inline_cap: u32) -> *mut Shape {
    root(proto, inline_cap, RootKind::Object, false)
}

/// The empty shape for a prototype, an inline capacity, a kind of object, and whether its objects
/// count the prototype. `proto` becomes a prototype, if it was not one.
pub(crate) fn root(proto: *mut Obj, inline_cap: u32, kind: RootKind, counted: bool) -> *mut Shape {
    root_in(proto, inline_cap, kind, counted, false)
}

/// `root`, in the lineage of ordinary objects or of prototypes (`is_proto`).
fn root_in(proto: *mut Obj, inline_cap: u32, kind: RootKind, counted: bool, is_proto: bool) -> *mut Shape {
    unsafe {
        if !proto.is_null() {
            mark_prototype(proto);
        }
        let key = (proto as usize, inline_cap, kind, counted, is_proto);
        if let Some(s) = (*rt()).roots.as_ref().and_then(|r| r.get(&key)) {
            return *s;
        }
        let s = Shape::new(proto, inline_cap, Vec::new(), Vec::new(), counted, core::ptr::null_mut(), kind, is_proto);
        (*rt()).roots.get_or_insert_with(HashMap::new).insert(key, s);
        s
    }
}

/// Makes `o` a prototype, when it is not one: it moves to the same layout in the `is_proto`
/// lineage, and the epoch moves ("The prototype epoch").
///
/// # Safety
///
/// `o` is a live object (of any kind that has a shape).
pub(crate) unsafe fn mark_prototype(o: *mut Obj) {
    unsafe {
        let shape = (*o).shape as *mut Shape;
        if shape.is_null() || (*shape).is_proto {
            return;
        }
        // A dictionary shape is this object's alone: it is marked where it is.
        if (*shape).dict {
            (*shape).is_proto = true;
            bump_proto_epoch();
            return;
        }
        (*o).shape = replay(root_in((*shape).proto, (*shape).inline_cap, (*shape).kind, (*shape).counted, true), shape, usize::MAX);
        bump_proto_epoch();
    }
}

/// Moves the prototype epoch: what was proved under it is no longer.
pub(crate) fn bump_proto_epoch() {
    unsafe {
        let e = &mut (*rt()).proto_epoch;
        *e = e.saturating_add(1);
    }
}

/// The epoch to prove a cache under, or `None` once it has stopped (after 2^32 moves): the
/// last value is never proved under, so a cache that holds it, or the 0 of a site never cached,
/// matches nothing.
#[inline]
pub(crate) fn epoch_for_cache() -> Option<u32> {
    let e = unsafe { (*rt()).proto_epoch };
    (e != u32::MAX).then_some(e)
}

/// The empty shape of functions whose prototype is `proto` (`Function.prototype`, or a parent
/// class for a class constructor, which is `counted`).
pub(crate) fn function_root(proto: *mut Obj, counted: bool) -> *mut Shape {
    root(proto, 0, RootKind::Function, counted)
}

/// The shape of an object literal with these keys, each with the kind of its slot (`Dyn` for any
/// value), all stored inline, with room for `cap` properties inline (`cap` >= the number of keys).
/// With no key of a number's kind, the shape the same definitions arrive at; with one, the typed
/// layout of the keys ("Typed layouts", `layout`; at most `structs::MAX_FIELDS` keys), whose
/// numbers' slots `NewObj` fills with numbers of their kinds (the verifier proves it).
pub(crate) fn literal_shape(fields: &[(u32, Ty)], cap: u32) -> *mut Shape {
    let s = unsafe { layout_from(root_shape(core::ptr::null_mut(), cap), fields) };
    unsafe { (*rt()).literals.get_or_insert_with(Default::default).insert(s as usize) };
    s
}

/// Whether `p` is the address of a shape `literal_shape` made: a tree shape with no prototype,
/// plain data properties only (perhaps with kinds), never freed. `NewObj` names one (the verifier
/// asks).
pub(crate) fn is_literal_shape(p: *const Shape) -> bool {
    unsafe { (*rt()).literals.as_ref().is_some_and(|l| l.contains(&(p as usize))) }
}

/// The shape of an object with this prototype and these keys, all stored inline.
pub(crate) fn object_shape(proto: *mut Obj, keys: &[u32]) -> *mut Shape {
    let mut s = root_shape(proto, keys.len() as u32);
    for k in keys {
        s = unsafe { Shape::child(s, *k) };
    }
    s
}
