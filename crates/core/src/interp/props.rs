//! Named properties and their inline caches. A property instruction carries its cache in the
//! words that follow it:
//!
//!   GetProp*, SetProp*   [op A B C] [atom] [shape: 2 words] [slot address: 2 words] [epoch]
//!
//! The atom and the shape pointers are this process's (`rt.rs`): bytecode with caches in it, or
//! with `NewObj`'s literal shape, cannot be saved or reused by another process as it is.
//!
//! The generic opcode looks the property up and, when the answer can be proved by a shape compare,
//! rewrites itself: the opcode byte becomes the cached form, C the slot, the shape words the
//! guard. A site's own cache holds one shape: a cached form that misses on another shape becomes
//! the form that asks the cache all such sites share (`poly.rs`), and stays that (`Site`). A shape
//! says which slots hold accessors (`rt::ACCESSOR`): an inherited accessor is cached as a call of
//! its getter or setter (`accessors.rs`), and so is an own one at a site of one shape; at a site
//! of several shapes an own accessor goes through the generic path every time (`property.rs`).
//! The cached forms of a data
//! property: an own inline slot (`GetPropOwn`, `SetPropOwn`), an own slot of the overflow array
//! (`GetPropExtra`, `SetPropExtra`: an object past its inline capacity, a function's or an
//! array's properties), a slot of an object up the prototype chain (`GetPropProto`), an added
//! property (`SetPropAdd`), the `length` of an array, a typed array or a string (`GetArrLen`).
//! `GetPropProto` and `SetPropAdd` depend on more than the receiver's shape (what its prototypes
//! have), so they are proved under the prototype epoch as well (`shape.rs`, "The prototype
//! epoch"), kept in the instruction's last word.
//!
//! A string receiver has its units and its `length`, then the properties of String.prototype
//! (`realm.rs`); a number those of Number.prototype, a boolean those of Boolean.prototype. A site
//! that reads a data property of a string's or a number's prototype (a method: `s.indexOf`) is
//! `GetPropProto` with that prototype, tagged, in its shape words (`primitive_site`). The slow
//! paths raise what JS raises (reading or writing a property of undefined / null, writing one on
//! a primitive or a read-only one, own or inherited, adding one to an object that is not
//! extensible: strict mode); what they cannot cache is `named.rs`'s. A function's `length` and
//! `name` come from its header and its `Proto` or table entry, a native constructor's
//! `prototype` is a field of the native, a constructor closure's `prototype` is made on first
//! read (`func.rs`). Also here: `NewObj`, an object literal with its final shape.
//!
//! `__proto__`: JS has an accessor of that name on `Object.prototype`, which no slot holds here
//! (one there would keep every add to a plain object from being cached: an add must prove that no
//! setter up the chain takes the name, `Shape::chain_blocks_add`). Its getter and setter run where
//! a lookup of `__proto__` finds no property of that name and an `Object.prototype` (of any
//! context, `realm::OBJECT_PROTOTYPE`) is on the receiver's chain: a read gives the receiver's
//! prototype (`proto_get`), a write sets it (`proto_set`), `in` finds it. What JS has besides is
//! not there: it is no own property of `Object.prototype` (no descriptor, not listed,
//! `hasOwnProperty` false), and deleting it changes nothing. An own `__proto__` (from JSON.parse,
//! a computed key) is an ordinary property, as in JS.

pub(super) use super::named::{get_named, get_primitive, set_named, set_other};
use super::{Ctl, St, poly, reg, set};
use crate::func;
use crate::js::Js;
use crate::object::{
    Array, Header, KIND_ARRAY, KIND_CLOSURE, KIND_NATIVE, KIND_OBJECT, KIND_PROXY, Native, OBJECT_HEAD, Obj, Object, incref_if_heap,
    inline_slots, is_function_kind,
};
use crate::opcode::{Op as O, a, b, c, len};
use crate::property::{inherited_accessor_slot, read_slot, slot_ptr};
use crate::rt::{self, ATOM_LENGTH, ATOM_NAME, ATOM_PROTO, ATOM_PROTOTYPE, Shape};
use crate::shape::epoch_for_cache;
use crate::value::Value;
use crate::vm::{Ty, Vm};

/// The words of the property instructions (`for_each_op!`): every cached form occupies what its
/// generic form does, since a site rewrites itself in place.
pub(super) const GET_LEN: usize = len(O::GetProp);
pub(super) const SET_LEN: usize = len(O::SetProp);
const _: () = assert!(
    len(O::GetPropOwn) == GET_LEN
        && len(O::GetPropProto) == GET_LEN
        && len(O::GetPropExtra) == GET_LEN
        && len(O::GetArrLen) == GET_LEN
        && len(O::SetPropOwn) == SET_LEN
        && len(O::SetPropExtra) == SET_LEN
        && len(O::SetPropAdd) == SET_LEN
        && len(O::GetPropGetter) == GET_LEN
        && len(O::SetPropSetter) == SET_LEN
        && len(O::GetPropPoly) == GET_LEN
        && len(O::SetPropPoly) == SET_LEN
        && len(O::SetPropNum) == SET_LEN
);

/// The word of a property instruction that holds the epoch its cache was proved under.
pub(super) const EPOCH_GET: usize = GET_LEN - 1;
pub(super) const EPOCH_SET: usize = SET_LEN - 1;
const _: () = assert!(EPOCH_GET == EPOCH_SET);

#[inline(always)]
pub(super) unsafe fn cached_shape(p: *const u32) -> *const Shape {
    unsafe { (p as *const *const Shape).read_unaligned() }
}

pub(super) unsafe fn write_shape(p: *mut u32, s: *const Shape) {
    unsafe { (p as *mut *const Shape).write_unaligned(s) }
}

/// The slot address a cache up the prototype chain reads (the fourth and fifth words).
#[inline(always)]
pub(super) unsafe fn cached_slot(pc: *const u32) -> *mut Value {
    unsafe { (pc.add(4) as *const *mut Value).read_unaligned() }
}

/// Where the generic path records what it proved for a receiver of `shape`: in the site's own
/// cache, or in the shared one (`poly.rs`) once the site has seen another shape.
#[derive(Clone, Copy)]
pub(super) struct Site {
    pc: *mut u32,
    shape: *const Shape,
    /// The site keeps (or now gets) the form that asks the shared cache.
    poly: bool,
    /// That form: `GetPropPoly` or `SetPropPoly`.
    poly_op: O,
    /// Nothing is recorded: the receiver's shape is a dictionary, which proves nothing
    /// (`shape.rs`, "Dictionary shapes").
    off: bool,
}

impl Site {
    /// The site at `pc`, reached by a receiver of `shape`. A site never cached, or whose own
    /// cache is for this very shape (it missed on the epoch), caches for itself; any other has
    /// now seen two shapes.
    unsafe fn of(pc: *mut u32, shape: *const Shape, generic: O, poly_op: O) -> Site {
        unsafe {
            let op = (*pc & 0xff) as u8;
            let poly = if op == generic as u8 {
                false
            } else if op == O::SetPropAdd as u8 {
                (*cached_shape(pc.add(2))).parent as *const Shape != shape
            } else if op == O::GetArrLen as u8 || op == poly_op as u8 {
                true
            } else {
                cached_shape(pc.add(2)) != shape
            };
            Site { pc, shape, poly, poly_op, off: (*shape).dict }
        }
    }

    /// The site becomes the form that asks the shared cache, with its inline entries (`poly.rs`):
    /// once; a site that is that form already keeps its entries.
    unsafe fn to_poly(self) {
        unsafe {
            let op = (*self.pc & 0xff) as u8;
            if op == self.poly_op as u8 || cfg!(feature = "no-ic") {
                return;
            }
            let own = op == O::GetPropOwn as u8 || op == O::SetPropOwn as u8;
            poly::empty_entries(self.pc, own);
            *self.pc = (*self.pc & 0xffff_ff00) | self.poly_op as u32;
        }
    }

    /// A write to a typed field in inline slot `slot` (`structs.rs`): the site's own cache
    /// only, `SetPropNum` with the slot's kind in the epoch word (0 `F64`, 1 `I32`). A site that
    /// has seen another shape asks the shared cache, which is never filled for such a slot: the
    /// write is looked up there each time.
    unsafe fn struct_field(self, slot: usize, kind: Ty) {
        unsafe {
            if self.off {
                return;
            }
            if self.poly {
                self.to_poly();
                return;
            }
            requicken(self.pc, O::SetPropNum, slot);
            write_shape(self.pc.add(2), self.shape);
            *self.pc.add(EPOCH_SET) = (kind == Ty::I32) as u32;
        }
    }

    /// An own data slot: `op` with `slot` for the site, `kind` for the shared cache.
    unsafe fn own(self, op: O, kind: usize, slot: usize) {
        unsafe {
            if self.off {
                return;
            }
            if self.poly {
                self.to_poly();
                poly::fill(self.shape, *self.pc.add(1), kind, slot, 0);
                if (kind == poly::GET_INLINE || kind == poly::SET_INLINE) && !cfg!(feature = "no-ic") {
                    poly::keep_inline(self.pc, self.shape, slot);
                }
            } else if slot < 256 {
                requicken(self.pc, op, slot);
                write_shape(self.pc.add(2), self.shape);
            }
        }
    }

    /// An own accessor in slot `slot` of the receiver: `op` (`GetPropGetter`, `SetPropSetter`)
    /// with the slot in C, no address and 0 in its epoch word (which no epoch is, so the inherited
    /// form's test fails for it): the pair is the receiver's own, read from that slot of each
    /// receiver of the shape (`accessors::accessor_pair`). The site's own cache only: the shared
    /// one has no such answer, and a site that has seen another shape is left as it is.
    unsafe fn own_accessor(self, op: O, slot: usize) {
        unsafe {
            if self.off || self.poly || slot >= 256 {
                return;
            }
            requicken(self.pc, op, slot);
            write_shape(self.pc.add(2), self.shape);
            (self.pc.add(4) as *mut usize).write_unaligned(0);
            *self.pc.add(EPOCH_GET) = 0;
        }
    }

    /// An answer that depends on the chain (the address `value`: a slot up the chain, or the
    /// shape an add leads to), proved under the prototype epoch; nothing once the epoch has
    /// stopped. A slot stays where it is while its holder keeps its shape: an overflow array
    /// moves only when a property is added or deleted. `c` is the site's C operand.
    unsafe fn chain(self, op: O, kind: usize, value: usize, c: usize) {
        unsafe {
            let Some(epoch) = epoch_for_cache() else { return };
            if self.off {
                return;
            }
            if self.poly {
                self.to_poly();
                poly::fill(self.shape, *self.pc.add(1), kind, value, epoch);
            } else {
                requicken(self.pc, op, c);
                if op == O::SetPropAdd {
                    write_shape(self.pc.add(2), value as *const Shape);
                } else {
                    write_shape(self.pc.add(2), self.shape);
                    (self.pc.add(4) as *mut usize).write_unaligned(value);
                }
                *self.pc.add(EPOCH_GET) = epoch;
            }
        }
    }
}

/// Rewrites the opcode byte and C of the instruction at `pc`.
pub(super) unsafe fn requicken(pc: *mut u32, op: O, slot: usize) {
    // `no-ic` keeps every site generic: the A/B that prices the caches.
    if cfg!(feature = "no-ic") && !matches!(op, O::GetProp | O::SetProp) {
        return;
    }
    unsafe { *pc = (*pc & 0x00ff_ff00) | op as u32 | (slot as u32) << 24 }
}

/// `NewObj A B C` + shape: an object with the literal's final shape, taking C values from R[B..];
/// the rest of the shape's inline slots (room for the properties defined after the plain prefix,
/// and the one an empty literal keeps for its first add) start undefined.
#[inline(always)]
pub(super) unsafe fn op_newobj(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let n = c(i);
        let shape = cached_shape(s.pc.add(1));
        let cap = (*shape).inline_cap as usize;
        // Up to 255 slots: past `MAX_SMALL` the cell is a block of its own.
        let o = rt::alloc_cell(OBJECT_HEAD + 8 * cap) as *mut Object;
        o.write(Object { obj: Obj { hdr: Header { rc: 1, kind: KIND_OBJECT, a: 0, b: 0, c: 0 }, shape }, extra: core::ptr::null_mut() });
        let src = reg(s, b(i));
        let dst = inline_slots(o);
        for j in 0..n {
            // Moved, not copied: the temporary gives its reference to the object.
            *dst.add(j) = *src.add(j);
            *src.add(j) = Value::UNDEFINED;
        }
        for j in n..cap {
            *dst.add(j) = Value::UNDEFINED;
        }
        set(reg(s, a(i)), Value::object(o as *const Header));
        s.pc = s.pc.add(len(O::NewObj));
        Ctl::Next
    }
}

#[inline(always)]
pub(super) unsafe fn op_getprop(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = check!(s, get_prop_slow(s.vm, s.base, s.pc as *mut u32, *reg(s, b(i))));
        set(reg(s, a(i)), v);
        s.pc = s.pc.add(GET_LEN);
        Ctl::Next
    }
}

/// The property is the receiver's own, in inline slot C, when the receiver has the cached shape.
#[inline(always)]
pub(super) unsafe fn op_getpropown(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let v = if x.is_object() && (*x.ptr::<Obj>()).shape == cached_shape(s.pc.add(2)) {
            let v = *inline_slots(x.ptr::<Object>()).add(c(i));
            incref_if_heap(v);
            v
        } else {
            check!(s, get_prop_slow(s.vm, s.base, s.pc as *mut u32, x))
        };
        set(reg(s, a(i)), v);
        s.pc = s.pc.add(GET_LEN);
        Ctl::Next
    }
}

/// The property is the receiver's own, in slot C of its overflow array (an object past its inline
/// capacity, or a function), when the receiver has the cached shape: the shape fixes the slot, and
/// every kind that has own properties keeps that array at the same place (`object::Closure`).
#[inline(always)]
pub(super) unsafe fn op_getpropextra(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let v = if x.is_object() && (*x.ptr::<Obj>()).shape == cached_shape(s.pc.add(2)) {
            let v = *(*x.ptr::<Object>()).extra.add(c(i));
            incref_if_heap(v);
            v
        } else {
            check!(s, get_prop_slow(s.vm, s.base, s.pc as *mut u32, x))
        };
        set(reg(s, a(i)), v);
        s.pc = s.pc.add(GET_LEN);
        Ctl::Next
    }
}

/// The property is a data property of an object up the receiver's prototype chain, at the cached
/// address: proved by the receiver's shape (it has no such property of its own, and its chain is
/// the same objects) and the prototype epoch (none of them changed its layout since). Or the
/// receiver is a string or a number, and the words say so (`primitive_hit`).
#[inline(always)]
pub(super) unsafe fn op_getpropproto(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let v = if x.is_object()
            && (*x.ptr::<Obj>()).shape == cached_shape(s.pc.add(2))
            && *s.pc.add(EPOCH_GET) == (*rt::rt()).proto_epoch
        {
            let v = *cached_slot(s.pc);
            incref_if_heap(v);
            v
        } else if let Some(v) = primitive_hit(s.pc, x) {
            v
        } else {
            check!(s, get_prop_slow(s.vm, s.base, s.pc as *mut u32, x))
        };
        set(reg(s, a(i)), v);
        s.pc = s.pc.add(GET_LEN);
        Ctl::Next
    }
}

/// `length` read where the generic path met an array, a typed array or a string: theirs, whatever
/// their shape (no own property or prototype can answer it for them: an array's and a string's
/// own `length`, a typed array's answered by its cell, `typedarray::named`); anything else takes
/// the generic read.
#[inline(always)]
pub(super) unsafe fn op_getarrlen(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let v = if x.is_object() && (*x.ptr::<Header>()).kind == KIND_ARRAY {
            Value::int((*x.ptr::<Array>()).len as i32)
        } else if x.is_string() {
            Value::int(crate::string::convert::length(x) as i32)
        } else if let Some(t) = crate::typedarray::as_typed(x) {
            Value::int((*t).len as i32)
        } else {
            check!(s, get_prop_slow(s.vm, s.base, s.pc as *mut u32, x))
        };
        set(reg(s, a(i)), v);
        s.pc = s.pc.add(GET_LEN);
        Ctl::Next
    }
}

/// What a function has without a slot (owned), asked after its own properties and before its
/// prototype's: its `length` and `name`, a native constructor's `prototype` field. `None` for
/// anything else, and for a receiver that is not a function. Out of the hit path of a plain
/// object: an own lookup that missed on one costs one compare here.
#[inline(always)]
pub(super) unsafe fn function_own(o: *mut Obj, kind: u8, atom: u32) -> Option<Value> {
    unsafe {
        if !is_function_kind(kind) {
            return None;
        }
        if atom == ATOM_LENGTH || atom == ATOM_NAME {
            // Deleted from this function, it is the first one up the chain that answers: a
            // prototype's slot is found by the caller's walk, a function's value without a slot
            // (`Function.prototype`'s) only here.
            let mut f = o;
            while func::gone(f, atom) {
                f = (*(*f).shape).proto;
                if f.is_null() || (*(*f).shape).find(atom).is_some() || !is_function_kind((*f).hdr.kind) {
                    return None;
                }
            }
            return Some(if atom == ATOM_LENGTH { func::function_length(f) } else { func::function_name(f) });
        }
        if kind == KIND_NATIVE && atom == ATOM_PROTOTYPE {
            let v = (*(o as *mut Native)).prototype;
            incref_if_heap(v);
            return Some(v);
        }
        None
    }
}

/// The slot a cache reads for a property that nothing on the receiver's chain has (`get_prop_slow`):
/// it holds undefined for the life of the process. A miss proved this way is the cached form of a
/// slot up the chain (`GetPropProto`, `poly::GET_CHAIN`) whose address is this one: proved by the
/// receiver's shape (it has no such property, and its chain is the same objects) and the prototype
/// epoch (none of them gained it since), so `x.m ?? x` of a typed array, or `v.x ?? v[0]` of an
/// array, is a shape compare, an epoch compare and a load where it was the whole chain's lookup.
static ABSENT: u64 = Value::UNDEFINED.bits();

/// Whether a miss of `atom` may be cached (`ABSENT`): what no kind of receiver answers without a
/// slot of its shape. Not a typed array's names (`length`, `byteLength`, `byteOffset`, `buffer`,
/// a number's text), an array's or a function's `length`, a function's `name` and `prototype`
/// (made on first read for a constructor closure), `__proto__` (`missing`): a site's shape may be
/// one that objects of several kinds share (a typed array's and an object's made with its
/// prototype), and the cache is proved by the shape alone.
#[inline(always)]
fn absent_cacheable(atom: u32) -> bool {
    !matches!(atom, ATOM_LENGTH | ATOM_NAME | ATOM_PROTOTYPE | ATOM_PROTO | rt::ATOM_BYTE_LENGTH | rt::ATOM_BYTE_OFFSET | rt::ATOM_BUFFER)
        && crate::typedarray::numeric_atom(atom).is_none()
}

/// What a property that nothing on `o`'s chain has reads as for `receiver` (`o` itself, or the
/// primitive whose prototype it is): undefined, except a constructor closure's `prototype`,
/// which is made now (`func::make_prototype`), and `__proto__`, JS's accessor (`proto_get`).
#[inline(always)]
pub(super) unsafe fn missing(o: *mut Obj, kind: u8, atom: u32, receiver: Value) -> Value {
    if kind == KIND_CLOSURE && atom == ATOM_PROTOTYPE {
        return unsafe { func::make_prototype(o) };
    }
    if atom == ATOM_PROTO {
        return unsafe { proto_get(o, receiver) };
    }
    Value::UNDEFINED
}

/// `receiver.__proto__` where no property of that name was found on the chain from `o`: the
/// getter of `Object.prototype.__proto__`, the receiver's prototype (null for none), when an
/// `Object.prototype` is on that chain; undefined otherwise (`Object.create(null)`). Owned.
#[cold]
#[inline(never)]
pub(crate) unsafe fn proto_get(o: *mut Obj, receiver: Value) -> Value {
    unsafe {
        if !crate::realm::inherits_object_prototype(o) {
            return Value::UNDEFINED;
        }
        crate::own::prototype_of(receiver).unwrap_or(Value::NULL)
    }
}

/// `x.__proto__ = v` where no property of that name was found on `x`'s chain and none there is
/// read-only or an accessor: the setter of `Object.prototype.__proto__` when an
/// `Object.prototype` is on the chain (`Some`: `UNDEFINED`, or `EXCEPTION` for the TypeError of
/// a prototype the object refuses, V8's messages); `None` when there is none, where the name is
/// an ordinary one. A `v` that is neither an object nor null changes nothing, and nor does a
/// primitive `x` (it has no prototype of its own to set).
#[cold]
#[inline(never)]
pub(crate) unsafe fn proto_set(js: Js, holder: *mut Obj, x: Value, v: Value) -> Option<Value> {
    unsafe {
        if !crate::realm::inherits_object_prototype(holder) {
            return None;
        }
        if !x.is_object() || !(v.is_object() || v == Value::NULL) {
            return Some(Value::UNDEFINED);
        }
        use crate::closing::ProtoRefused;
        let msg = match crate::closing::set_prototype(x, v) {
            None => return Some(Value::UNDEFINED),
            Some(ProtoRefused::NotExtensible) => format!("{} is not extensible", crate::property::object_tag(x)),
            Some(ProtoRefused::Cycle) => "Cyclic __proto__ value".to_string(),
            Some(ProtoRefused::Immutable) => "Immutable prototype object 'Object.prototype' cannot have their prototype set".to_string(),
        };
        Some(js.type_error(&msg))
    }
}

/// What a `GetPropProto` cached for a string or a number (`primitive_site`) keeps in its shape
/// words: the address of the prototype its property is looked up on, with this bit set, which no
/// shape's address has (a shape is a boxed struct), so no object's shape matches it.
const PRIMITIVE_TAG: usize = 1;

/// The prototype a named property of `x` is looked up on when `x` is a string or a number
/// (`named::get_primitive`: the current context's `String.prototype` or `Number.prototype`); null
/// for anything else, and outside a VM's life.
#[inline(always)]
fn primitive_proto(x: Value) -> *mut Obj {
    if x.is_string() {
        crate::realm::string_prototype()
    } else if x.is_int() || x.is_double() {
        crate::realm::number_prototype()
    } else {
        core::ptr::null_mut()
    }
}

/// The value the `GetPropProto` at `pc` reads for a string or a number `x` (owned), when its words
/// were cached for the prototype `x`'s properties come from (`primitive_site`): the property is a
/// data property of that prototype or of one up its chain, at the cached address (or nothing has
/// it: `ABSENT`), proved by the prototype itself (the current context's, the one the lookup would
/// take) and the epoch (it is a prototype: no object of the chain changed its layout since).
/// `None` for anything else.
#[inline(always)]
pub(crate) unsafe fn primitive_hit(pc: *const u32, x: Value) -> Option<Value> {
    unsafe {
        let p = primitive_proto(x);
        if !p.is_null() && cached_shape(pc.add(2)) as usize == p as usize | PRIMITIVE_TAG && *pc.add(EPOCH_GET) == (*rt::rt()).proto_epoch {
            let v = *cached_slot(pc);
            incref_if_heap(v);
            Some(v)
        } else {
            None
        }
    }
}

/// A read of the property `atom` of a string or a number `x` at the site `pc`, on the generic
/// path: a site that is still generic (or this very cache, its epoch passed) becomes
/// `GetPropProto` for `x`'s kind (`primitive_hit`) when the lookup `named::get_primitive` makes
/// finds a data property on the prototype or up its chain (or nothing, for a name no kind of
/// receiver answers without a slot: `absent_cacheable`). A getter there is not cached (it runs
/// with the primitive as `this`), nor is a site that has cached anything else. The prototype is
/// made one (`shape::mark_prototype`) if it is not yet, so that every change of its layout moves
/// the epoch.
#[inline(never)]
unsafe fn primitive_site(pc: *mut u32, x: Value, atom: u32) {
    unsafe {
        let p = primitive_proto(x);
        if p.is_null() {
            return;
        }
        let tag = (p as usize | PRIMITIVE_TAG) as *const Shape;
        let op = (*pc & 0xff) as u8;
        if !(op == O::GetProp as u8 || (op == O::GetPropProto as u8 && cached_shape(pc.add(2)) == tag)) {
            return;
        }
        crate::shape::mark_prototype(p);
        let ps = (*p).shape;
        let found = match (*ps).find(atom) {
            Some(slot) => Some((p, slot)),
            None => crate::object::lookup((*ps).proto, atom),
        };
        let at = match found {
            Some((holder, slot)) if !(*(*holder).shape).is_accessor(slot) => slot_ptr(holder, slot) as usize,
            Some(_) => return,
            None if absent_cacheable(atom) => &raw const ABSENT as usize,
            None => return,
        };
        let Some(epoch) = epoch_for_cache() else { return };
        requicken(pc, O::GetPropProto, 0);
        if (*pc & 0xff) as u8 != O::GetPropProto as u8 {
            return;
        }
        write_shape(pc.add(2), tag);
        (pc.add(4) as *mut usize).write_unaligned(at);
        *pc.add(EPOCH_GET) = epoch;
    }
}

/// The site at `pc` read the `length` of an array, a typed array or a string: a generic one
/// becomes `GetArrLen`, which answers the three. A site that has a shape cached keeps it: what it
/// meets of the three is answered by the generic path.
#[inline(always)]
unsafe fn length_site(pc: *mut u32) {
    unsafe {
        if (*pc & 0xff) as u8 == O::GetProp as u8 {
            requicken(pc, O::GetArrLen, 0);
        }
    }
}

/// The generic lookup. Returns an owned value (or `EXCEPTION`) and caches what it proved for the
/// instruction at `pc` (`Site`). The lookup itself is `lookup` (object.rs), copied here because it caches as it goes. An
/// accessor's getter runs above the frame at `base` (`Js::frame`).
#[inline(never)]
pub(super) unsafe fn get_prop_slow(vm: *mut Vm, base: *mut Value, pc: *mut u32, x: Value) -> Value {
    unsafe {
        let atom = *pc.add(1);
        if !x.is_object() {
            // A string's `length` is `GetArrLen`'s too; another name of a string's or a
            // number's, `GetPropProto`'s.
            if atom == ATOM_LENGTH && x.is_string() {
                length_site(pc);
            } else {
                primitive_site(pc, x, atom);
            }
            return get_primitive(Js::frame(vm, base), x, atom);
        }
        let o = x.ptr::<Obj>();
        let kind = (*o).hdr.kind;
        if kind == KIND_PROXY {
            return crate::proxy::get_atom(Js::frame(vm, base), x, atom, x);
        }
        if kind == crate::typedarray::KIND_TYPED
            && let Some(v) = crate::typedarray::named(o as *const crate::typedarray::Typed, atom)
        {
            if atom == ATOM_LENGTH {
                length_site(pc);
            }
            return v;
        }
        if kind == KIND_ARRAY && atom == ATOM_LENGTH {
            length_site(pc);
            return Value::int((*(o as *mut Array)).len as i32);
        }
        let shape = (*o).shape;
        let site = Site::of(pc, shape, O::GetProp, O::GetPropPoly);
        // Own: a plain object's, a function's or an array's named one.
        if let Some(slot) = (*shape).find(atom) {
            if (*shape).is_accessor(slot) {
                site.own_accessor(O::GetPropGetter, slot);
                return read_slot(Js::frame(vm, base), o, slot, x);
            }
            let cap = (*shape).inline_cap as usize;
            let v = if slot < cap {
                site.own(O::GetPropOwn, poly::GET_INLINE, slot);
                *inline_slots(o as *mut Object).add(slot)
            } else {
                site.own(O::GetPropExtra, poly::GET_EXTRA, slot - cap);
                *(*(o as *mut Object)).extra.add(slot - cap)
            };
            incref_if_heap(v);
            return v;
        }
        // Past the own lookup, so that a plain object's hit does not pay for it.
        if kind != KIND_OBJECT
            && let Some(v) = function_own(o, kind, atom)
        {
            return v;
        }
        let mut holder = (*shape).proto;
        while !holder.is_null() {
            let hs = (*holder).shape;
            if let Some(slot) = (*hs).find(atom) {
                let p = slot_ptr(holder, slot);
                if (*hs).is_accessor(slot) {
                    site.chain(O::GetPropGetter, poly::GET_GETTER, p as usize, 0);
                    return read_slot(Js::frame(vm, base), holder, slot, x);
                }
                site.chain(O::GetPropProto, poly::GET_CHAIN, p as usize, 0);
                let v = *p;
                incref_if_heap(v);
                return v;
            }
            holder = (*hs).proto;
        }
        if absent_cacheable(atom) {
            site.chain(O::GetPropProto, poly::GET_CHAIN, &raw const ABSENT as usize, 0);
        }
        missing(o, kind, atom, x)
    }
}

/// `SetProp A B C`: R[A].name = R[B].
#[inline(always)]
pub(super) unsafe fn op_setprop(s: &mut St, i: u32) -> Ctl {
    unsafe {
        check!(s, set_prop_slow(s.vm, s.base, s.pc as *mut u32, *reg(s, a(i)), *reg(s, b(i))));
        s.pc = s.pc.add(SET_LEN);
        Ctl::Next
    }
}

#[inline(always)]
pub(super) unsafe fn op_setpropown(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let v = *reg(s, b(i));
        if x.is_object() && (*x.ptr::<Obj>()).shape == cached_shape(s.pc.add(2)) {
            incref_if_heap(v);
            set(inline_slots(x.ptr::<Object>()).add(c(i)), v);
        } else {
            check!(s, set_prop_slow(s.vm, s.base, s.pc as *mut u32, x, v));
        }
        s.pc = s.pc.add(SET_LEN);
        Ctl::Next
    }
}

/// A typed field in inline slot C (`structs.rs`), when the receiver has the cached shape and
/// the value is a number: stored as the slot's kind (the epoch word: 0 an `F64`, 1 an `I32`).
/// Nothing is released (the slot holds a number). Any other value converts on the generic path.
#[inline(always)]
pub(super) unsafe fn op_setpropnum(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let v = *reg(s, b(i));
        let kind = if *s.pc.add(EPOCH_SET) == 0 { Ty::F64 } else { Ty::I32 };
        if x.is_object()
            && (*x.ptr::<Obj>()).shape == cached_shape(s.pc.add(2))
            && let Some(n) = crate::structs::value_of_kind(kind, v)
        {
            *inline_slots(x.ptr::<Object>()).add(c(i)) = n;
        } else {
            check!(s, set_prop_slow(s.vm, s.base, s.pc as *mut u32, x, v));
        }
        s.pc = s.pc.add(SET_LEN);
        Ctl::Next
    }
}

/// An own data property in slot C of the overflow array, as `GetPropExtra` reads one.
#[inline(always)]
pub(super) unsafe fn op_setpropextra(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let v = *reg(s, b(i));
        if x.is_object() && (*x.ptr::<Obj>()).shape == cached_shape(s.pc.add(2)) {
            incref_if_heap(v);
            set((*x.ptr::<Object>()).extra.add(c(i)), v);
        } else {
            check!(s, set_prop_slow(s.vm, s.base, s.pc as *mut u32, x, v));
        }
        s.pc = s.pc.add(SET_LEN);
        Ctl::Next
    }
}

/// A property the receiver does not have yet, added in inline slot C: when the receiver has the
/// shape the cached one adds to (its parent), it moves to the cached shape. The slot is free, so
/// nothing is released. The epoch proves that the write still meets no setter up the chain.
#[inline(always)]
pub(super) unsafe fn op_setpropadd(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let v = *reg(s, b(i));
        let child = cached_shape(s.pc.add(2));
        if x.is_object()
            && (*x.ptr::<Obj>()).shape == (*child).parent as *const Shape
            && *s.pc.add(EPOCH_SET) == (*rt::rt()).proto_epoch
        {
            incref_if_heap(v);
            *inline_slots(x.ptr::<Object>()).add(c(i)) = v;
            (*x.ptr::<Obj>()).shape = child;
        } else {
            check!(s, set_prop_slow(s.vm, s.base, s.pc as *mut u32, x, v));
        }
        s.pc = s.pc.add(SET_LEN);
        Ctl::Next
    }
}

/// `UNDEFINED`, or `EXCEPTION`. Caches a write to an own writable data property, and an add.
#[inline(never)]
pub(super) unsafe fn set_prop_slow(vm: *mut Vm, base: *mut Value, pc: *mut u32, x: Value, v: Value) -> Value {
    unsafe {
        let atom = *pc.add(1);
        if !x.is_object() || (*x.ptr::<Header>()).kind != KIND_OBJECT {
            return set_other(Js::frame(vm, base), x, atom, v);
        }
        let o = x.ptr::<Obj>();
        let shape = (*o).shape;
        let site = Site::of(pc, shape, O::SetProp, O::SetPropPoly);
        let cap = (*shape).inline_cap as usize;
        // A typed field (`structs.rs`): a number stored as its kind, cached as `SetPropNum`;
        // any other value is converted by the generic path, which then writes the number.
        if (*shape).kinds.is_some()
            && let Some(slot) = (*shape).find(atom)
            && let Some(kind) = crate::structs::kind(shape, slot)
        {
            let Some(n) = crate::structs::value_of_kind(kind, v) else { return set_named(Js::frame(vm, base), o, atom, v) };
            site.struct_field(slot, kind);
            *inline_slots(o as *mut Object).add(slot) = n;
            return Value::UNDEFINED;
        }
        match (*shape).find(atom) {
            Some(slot) if !(*shape).is_accessor(slot) && !(*shape).has_readonly => {
                if slot < cap {
                    site.own(O::SetPropOwn, poly::SET_INLINE, slot);
                } else {
                    site.own(O::SetPropExtra, poly::SET_EXTRA, slot - cap);
                }
                incref_if_heap(v);
                set(slot_ptr(o, slot), v);
                return Value::UNDEFINED;
            }
            // A new property in a free inline slot of an extensible object, which meets no setter
            // and no read-only property up the chain: the add is cached (the new shape, whose
            // parent is the shape it applies to) under the epoch. Not for a prototype, whose
            // change of shape has to move the epoch (`add`).
            None if (*shape).keys.len() < cap.min(256)
                && (*shape).extensible
                && atom != ATOM_PROTO
                && !(*shape).is_proto
                && !(*shape).dict
                && !Shape::chain_blocks_add(shape, atom) =>
            {
                let slot = (*shape).keys.len();
                incref_if_heap(v);
                *inline_slots(o as *mut Object).add(slot) = v;
                let child = Shape::child(shape as *mut Shape, atom);
                (*o).shape = child;
                site.chain(O::SetPropAdd, poly::SET_ADD, child as usize, slot);
                return Value::UNDEFINED;
            }
            // A write that meets an accessor up the chain: cached as a call of its setter.
            None => {
                if let Some(p) = inherited_accessor_slot(o, atom) {
                    site.chain(O::SetPropSetter, poly::SET_SETTER, p as usize, 0);
                }
            }
            // An own accessor: cached as a call of its setter, at a site of one shape.
            Some(slot) if (*shape).is_accessor(slot) => site.own_accessor(O::SetPropSetter, slot),
            _ => {}
        }
        set_named(Js::frame(vm, base), o, atom, v)
    }
}
