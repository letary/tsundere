//! Functions as objects: what kind of function a closure is (`Proto::flags`), its `name`, the
//! `prototype` a constructor gets on first need, the object `new` makes, bound functions, and the
//! registry that lets the cycles the engine itself makes be released when the VM is dropped.
//!
//! A function's own properties are ordinary properties in its overflow array (`object.rs`), with
//! shapes of their own (`rt::function_root`). `length` and `name` are not stored: they are read
//! from the function (its parameter count, its `Proto`'s or table entry's name), and they are
//! read-only, as in JS (a definition of either, or closing the function, makes them slots:
//! `descriptor.rs`). A constructor's `prototype` is made the first time something needs it (a
//! read, `new`, `instanceof`, a look at its descriptor, closing the function, a change of its
//! prototype): a plain object whose `constructor` is the function, both hidden, the `prototype`
//! not configurable.
//! That is a cycle (F -> prototype -> constructor -> F) the program did not make, and there is no
//! cycle collector: every such pair, and every class's, is registered here with a count each and
//! taken apart when the VM is dropped (`release`), so the count balance at exit stays at zero.
//! Cycles the program makes itself (an object that holds itself) are still leaks.

use crate::js::Js;
use crate::object::{
    BOUND_HEAD, Bound, Closure, Header, KIND_BOUND, KIND_CLOSURE, KIND_NATIVE, KIND_OBJECT, Native, OBJECT_HEAD, Obj, Object,
    bound_args, decref, decref_if_heap, incref, incref_if_heap, slot_value,
};
use crate::opcode::{Op, enc_abc};
use crate::property::{Def, define, slot_ptr};
use crate::realm::{self, INSTANCE_SLOTS};
use crate::rt::{self, ATOM_CONSTRUCTOR, ATOM_LENGTH, ATOM_NAME, ATOM_PROTOTYPE, FIXED, HIDDEN, READONLY, RootKind, Shape};
use crate::string;
use crate::value::Value;
use crate::vm::{Proto, Vm};

/// `new` accepts it: an ordinary function or a class (not an arrow, a method, an accessor).
pub const CTOR: u8 = 1;
/// A class constructor: its `prototype` is made with it; its first instruction throws when it was
/// called without `new` (`NewTarget`).
pub const CLASS: u8 = 2;
/// A derived class's constructor: `this` is unbound until `super(...)` returns, so `new` makes no
/// object for it.
pub const DERIVED: u8 = 4;
/// The implicit constructor of a derived class without fields (`constructor(...a) { super(...a) }`):
/// `new` constructs its parent directly, with the same new target, and never enters it.
pub const FORWARD: u8 = 8;
/// Its first instruction takes the new target (`NewTarget`): `new` hands it over in the VM.
pub const NEW_TARGET: u8 = 16;
/// A generator function: a call makes a generator object and runs nothing of the body yet
/// (`GenStart`, `interp/generator.rs`). Not a constructor.
pub const GENERATOR: u8 = 32;
/// An async function (`AsyncStart`); with `GENERATOR`, an async generator function. Not a
/// constructor; an async function has no `prototype`.
pub const ASYNC: u8 = 64;

/// The bigger an instance's inline capacity may be: what `Proto::inst_slots` counts to. Past
/// `MAX_SMALL` the cell is a block of its own, which costs its `new` more; a class chain of more
/// fields than this gets no layout at all, and then no typed read of its fields ever hits, which
/// costs every read. So the limit is the counter's, not a small cell's.
const MAX_INSTANCE_SLOTS: u32 = 255;

/// The flags of a closure's function.
#[inline(always)]
pub(crate) unsafe fn flags(c: *mut Obj) -> u8 {
    unsafe { (*(*(c as *mut Closure)).proto).flags }
}

/// IsConstructor: a closure with `CTOR`, a native with a `prototype`, a function bound to one.
pub(crate) unsafe fn is_constructor(f: Value) -> bool {
    unsafe {
        if !f.is_object() {
            return false;
        }
        let o = f.ptr::<Obj>();
        match (*o).hdr.kind {
            KIND_CLOSURE => !(*(o as *mut Closure)).proto.is_null() && flags(o) & CTOR != 0,
            KIND_NATIVE => (*(o as *mut Native)).prototype != Value::UNDEFINED,
            KIND_BOUND => is_constructor((*(o as *mut Bound)).target),
            _ => false,
        }
    }
}

/// A function's `name` (owned): a native's table name, a JS function's declared (or inferred)
/// name, "" for an anonymous one (the compiler names those `<fn>`, `<arrow>`, ...), "bound f" for
/// a bound function.
pub(crate) unsafe fn function_name(o: *mut Obj) -> Value {
    unsafe {
        let atom = match (*o).hdr.kind {
            KIND_NATIVE => (*(o as *mut Native)).name,
            KIND_BOUND => (*(o as *mut Bound)).name,
            _ => match (*(o as *mut Closure)).proto.as_ref() {
                Some(p) if !p.name.starts_with('<') => rt::intern(&p.name),
                _ => rt::intern(""),
            },
        };
        rt::atom_string(atom)
    }
}

/// Whether the function's `length` or `name` (`atom`) was deleted: it has no slot for it and
/// must not answer the value it has without one. A function with no property of its own, the
/// usual one, is answered by its empty shape.
#[inline(always)]
pub(crate) unsafe fn gone(o: *mut Obj, atom: u32) -> bool {
    unsafe {
        let shape = &*(*o).shape;
        !shape.keys.is_empty() && shape.find(if atom == rt::ATOM_LENGTH { rt::SYM_GONE_LENGTH } else { rt::SYM_GONE_NAME }).is_some()
    }
}

/// Notes that the function's `length` or `name` was deleted (`gone`).
pub(crate) unsafe fn forget(o: *mut Obj, atom: u32) {
    unsafe {
        if !gone(o, atom) {
            let key = if atom == rt::ATOM_LENGTH { rt::SYM_GONE_LENGTH } else { rt::SYM_GONE_NAME };
            define(o, key, Value::TRUE, Def::Data, HIDDEN);
        }
    }
}

/// A function's `length`: a native's arity (its table entry's), a closure's parameters before
/// the first default or rest (`Proto::length`: the header's count is a rest function's marker),
/// a bound function's what `bind` computed.
pub(crate) unsafe fn function_length(o: *mut Obj) -> Value {
    unsafe {
        match (*o).hdr.kind {
            KIND_BOUND => Value::literal((*(o as *mut Bound)).length),
            KIND_CLOSURE => match (*(o as *mut Closure)).proto.as_ref() {
                Some(p) => Value::int(p.length as i32),
                None => Value::int(0),
            },
            _ => Value::int((*o).hdr.a as i32),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// `prototype`

/// The `prototype` a constructor closure gets the first time it is needed: a new object whose
/// `constructor` is the closure, both properties hidden, the pair registered (see the module
/// comment). Owned; undefined for a closure that is not a constructor.
pub(crate) unsafe fn make_prototype(f: *mut Obj) -> Value {
    unsafe {
        if (*(f as *mut Closure)).proto.is_null() {
            return Value::UNDEFINED;
        }
        // A generator function's `prototype` is what its generators inherit from: an object
        // that inherits the generator methods (an async generator's, for an async one) and has
        // no `constructor`.
        if flags(f) & GENERATOR != 0 {
            let gp = if flags(f) & ASYNC != 0 { realm::async_generator_prototype() } else { realm::generator_prototype() };
            let p = if gp.is_null() { plain_object(1) } else { alloc_object(rt::root_shape(gp, 1)) };
            define(f, ATOM_PROTOTYPE, p, Def::Data, HIDDEN | FIXED);
            return p;
        }
        if flags(f) & CTOR == 0 {
            return Value::UNDEFINED;
        }
        let p = plain_object(8);
        link_prototype(f, p);
        p
    }
}

/// `f.prototype = p` and `p.constructor = f` (hidden), registered: what a class and a constructor's
/// first `prototype` share.
pub(crate) unsafe fn link_prototype(f: *mut Obj, p: Value) {
    unsafe {
        let fv = Value::object(f as *const Header);
        // A class's `prototype` cannot be written; an ordinary function's can. Neither can be
        // deleted or reconfigured.
        let ro = if flags(f) & CLASS != 0 { READONLY } else { 0 };
        define(f, ATOM_PROTOTYPE, p, Def::Data, HIDDEN | FIXED | ro);
        define(p.ptr(), ATOM_CONSTRUCTOR, fv, Def::Data, HIDDEN);
        register(fv, p);
    }
}

/// `f.prototype` as `new` and `instanceof` read it (owned): a closure's own data property (made on
/// first need), a native constructor's field, undefined for anything else. Reads no accessor: a
/// function's `prototype` is a data property in JS, and nothing here can make it otherwise.
pub(crate) unsafe fn prototype_of(f: Value) -> Value {
    unsafe {
        if !f.is_object() {
            return Value::UNDEFINED;
        }
        let o = f.ptr::<Obj>();
        match (*o).hdr.kind {
            KIND_NATIVE => {
                let v = (*(o as *mut Native)).prototype;
                incref_if_heap(v);
                v
            }
            KIND_CLOSURE => match (*(*o).shape).find(ATOM_PROTOTYPE) {
                Some(slot) if !(*(*o).shape).is_accessor(slot) => {
                    let v = slot_value(o, slot);
                    incref_if_heap(v);
                    v
                }
                Some(_) => Value::UNDEFINED,
                None => make_prototype(o),
            },
            _ => Value::UNDEFINED,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The registry of the engine's cycles

/// Every (function, prototype) pair the engine linked, a count on each.
static mut MADE: Vec<(Value, Value)> = Vec::new();

/// Notes a function and the prototype linked to it. They hold each other (`prototype`,
/// `constructor`), which the cycle collector undoes when nothing else holds them (`gc.rs`):
/// nothing is kept here any more.
pub(crate) fn register(f: Value, p: Value) {
    let _ = (f, p);
}

/// Takes the registered pairs apart (the end of a run: nothing runs after it): every property of
/// each function and prototype is cleared, and so is every variable the function captured, which
/// breaks the cycles through them (the `constructor` link, the methods and the constructor that
/// capture the cell holding their class), then the counts are given back.
pub(crate) fn release() {
    unsafe {
        let made = core::mem::take(&mut *(&raw mut MADE));
        for (f, p) in &made {
            clear(f.ptr());
            clear(p.ptr());
            if (*f.ptr::<Header>()).kind == KIND_CLOSURE {
                let c = f.ptr::<Closure>();
                for j in 0..(*c).obj.hdr.c as usize {
                    let cell = (*crate::object::upvalues(c).add(j)).ptr::<crate::object::Cell>();
                    let v = core::mem::replace(&mut (*cell).value, Value::UNDEFINED);
                    decref_if_heap(v);
                }
            }
        }
        for (f, p) in made {
            decref(f);
            decref(p);
        }
    }
}

/// Every own property of `o` set to undefined (the shape stays: nothing reads it again).
unsafe fn clear(o: *mut Obj) {
    unsafe {
        for slot in 0..(*(*o).shape).keys.len() {
            let p = slot_ptr(o, slot);
            let v = core::mem::replace(&mut *p, Value::UNDEFINED);
            decref_if_heap(v);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The object `new` makes

/// A plain object with no properties whose prototype is `proto` (an object, counted: a
/// prototype of the program's; null: none), with `cap` inline slots.
pub(crate) unsafe fn new_object(proto: Value, cap: u32) -> Value {
    unsafe {
        let shape = if proto.is_object() {
            rt::root(proto.ptr(), cap, RootKind::Object, true)
        } else {
            rt::root_shape(core::ptr::null_mut(), cap)
        };
        alloc_object(shape)
    }
}

/// A plain object with no properties that inherits from `Object.prototype` (none in a realm
/// without it), as an object literal does, with `cap` inline slots. The realm's prototype is not
/// counted: it lives as long as the VM.
pub(crate) unsafe fn plain_object(cap: u32) -> Value {
    unsafe { alloc_object(rt::root_shape((*rt::rt()).object_proto, cap)) }
}

/// A new object of an empty shape (a root), counting its prototype when the shape says so; or of
/// a class's layout (`layout_shape`), each field undefined, a typed layout's number a zero of its
/// kind (`structs.rs`).
pub(crate) unsafe fn alloc_object(shape: *mut Shape) -> Value {
    unsafe {
        let cap = (*shape).inline_cap as usize;
        let o = rt::alloc_cell(OBJECT_HEAD + 8 * cap) as *mut Object;
        o.write(Object { obj: Obj { hdr: Header { rc: 1, kind: KIND_OBJECT, a: 0, b: 0, c: 0 }, shape }, extra: core::ptr::null_mut() });
        if let Some(kinds) = (*shape).kinds.as_deref() {
            for (i, k) in kinds.iter().enumerate() {
                *crate::object::inline_slots(o).add(i) = crate::structs::zero(*k);
            }
        } else {
            for i in 0..(&(*shape).keys).len() {
                *crate::object::inline_slots(o).add(i) = Value::UNDEFINED;
            }
        }
        if (*shape).counted {
            incref(Value::object((*shape).proto as *const Header));
        }
        Value::object(o as *const Header)
    }
}

/// The object `new` makes for a JS constructor whose new target is `nt` (OrdinaryCreateFromConstructor):
/// its prototype is `nt.prototype` when that is an object, else `Object.prototype`; its inline slots what
/// `nt`'s function expects (`Proto::inst_slots`); its shape its class's layout (`layout_shape`),
/// else the empty one. The shape is kept on `nt`'s `Proto` while the prototype stays the same
/// (and the epoch, for a layout), so a `new` in a loop does not look it up.
pub(crate) unsafe fn new_this(nt: Value) -> Value {
    unsafe {
        // The usual `new`: the same constructor as last time, its `prototype` the same object.
        if nt.is_object()
            && (*nt.ptr::<Header>()).kind == KIND_CLOSURE
            && let Some(shape) = cached_shape(nt.ptr::<Closure>())
        {
            return alloc_object(shape);
        }
        let proto = prototype_of(nt);
        let p: *mut Proto = if nt.is_object() && (*nt.ptr::<Header>()).kind == KIND_CLOSURE {
            (*nt.ptr::<Closure>()).proto as *mut Proto
        } else {
            core::ptr::null_mut()
        };
        let cap = if p.is_null() { INSTANCE_SLOTS } else { ((*p).inst_slots as u32).clamp(INSTANCE_SLOTS, MAX_INSTANCE_SLOTS) };
        let r = if !proto.is_object() {
            plain_object(cap)
        } else {
            // A layout's proof is the prototype epoch's (`layout_shape`), read once the prototype
            // is one: the first `new` makes it one, which moves the epoch (`shape::layout` would,
            // after the epoch was read, and the cache would hold for no `new` after it: a
            // `NewStruct`'s first instance in compiled code left it).
            crate::shape::mark_prototype(proto.ptr());
            let mut under = None;
            let shape = match crate::shape::epoch_for_cache().and_then(|e| Some((layout_shape(nt, proto.ptr(), cap)?, e))) {
                Some((s, e)) => {
                    under = Some(e);
                    s
                }
                None => rt::root(proto.ptr(), cap, RootKind::Object, true),
            };
            if !p.is_null() {
                let fs = (*nt.ptr::<Obj>()).shape;
                // Read as a data property by the fast path above.
                // Not under a dictionary shape, which no cache is proved by.
                if let Some(slot) = (*fs).find(ATOM_PROTOTYPE).filter(|s| !(*fs).is_accessor(*s) && !(*fs).dict) {
                    (*p).inst_shape = shape;
                    match under {
                        Some(e) => {
                            (*p).inst_epoch = e;
                            (*p).inst_epoch_at = &raw const (*rt::rt()).proto_epoch;
                        }
                        None => {
                            (*p).inst_epoch = 0;
                            (*p).inst_epoch_at = &raw const (*p).inst_epoch;
                        }
                    }
                    (*p).inst_fn_shape = fs;
                    (*p).inst_proto_slot = slot as u32;
                    let size = OBJECT_HEAD + 8 * (*shape).inline_cap as usize;
                    (*p).inst_free = if size <= rt::MAX_SMALL { rt::free_head(size) } else { core::ptr::null_mut() };
                    let zeros: Box<[u64]> = match (*shape).kinds.as_deref() {
                        Some(kinds) => kinds.iter().map(|k| crate::structs::zero(*k).0).collect(),
                        None => (&(*shape).keys).iter().map(|_| Value::UNDEFINED.0).collect(),
                    };
                    (*p).inst_zeros_at = zeros.as_ptr();
                    (*p).inst_nzeros = zeros.len() as u32;
                    (*p).inst_zeros = zeros;
                    // Whether `NewStruct` may make an instance of this shape by its fields'
                    // places (`Proto::inst_whole`).
                    (*p).inst_whole = (!(&(*p).layout_fields).is_empty() && crate::structs::is_layout_of(shape, &(*p).layout_fields)) as u8;
                }
            }
            alloc_object(shape)
        };
        decref_if_heap(proto);
        r
    }
}

/// The shape `new_this` gives an instance of the closure `cl` from its function's cache
/// (`Proto::inst_shape`), when the cache holds for it: the closure has the shape it had then (its
/// `prototype` in the same slot), that `prototype` is the object the shape was made for and is
/// still a prototype, and the epoch the shape was proved under stands (a class's layout's). What
/// `new` checks before it makes an instance with no lookup, and what `NewStruct` checks before it
/// reads `Proto::inst_whole` (compiled code checks the same: `new_inline`, `new_struct`).
///
/// # Safety
///
/// `cl` is a live closure.
#[inline(always)]
pub(crate) unsafe fn cached_shape(cl: *mut Closure) -> Option<*mut Shape> {
    unsafe {
        let p = (*cl).proto as *mut Proto;
        if !p.is_null() && !(*p).inst_shape.is_null() && (*cl).obj.shape == (*p).inst_fn_shape && *(*p).inst_epoch_at == (*p).inst_epoch {
            let proto = *slot_ptr(cl as *mut Obj, (*p).inst_proto_slot as usize);
            if proto.is_object()
                && (*(*p).inst_shape).proto == proto.ptr()
                // A new prototype at the address of the one the root was made for is not one
                // yet: `root` makes it one.
                && (*(*proto.ptr::<Obj>()).shape).is_proto
            {
                return Some((*p).inst_shape);
            }
        }
        None
    }
}

/// The most fields a class's layout gives an instance at its `new` (`layout_shape`): its inline
/// slots.
pub const MAX_LAYOUT_FIELDS: usize = MAX_INSTANCE_SLOTS as usize;

/// The shape `new` gives an instance whose new target is the class `nt`, of the prototype `proto`
/// (docs/objects.md, "Class layouts"): the fields the class and the classes it extends declare
/// (`Proto::layout_fields`), the furthest class's first, as the definitions of a `new` add them one
/// after another, each a data property in an inline slot (`shape::layout`). A name more than one
/// class lists keeps its first place and the kind the furthest class gives it. With no field of a
/// number's kind, an ordinary tree shape: what the same definitions on an empty object arrive at,
/// so every cache and every later change of the object's shape is what it was. With one, the
/// typed layout of those keys (`shape.rs`, "Typed layouts"), which any change of the object's
/// shape leaves for the ordinary one.
///
/// A name some object of the instance's prototype chain has a property of (a setter, a getter, a
/// read-only property, a default a constructor reads) is left out: with the property the
/// instance's own from the start, an assignment in a constructor would write it where JS calls
/// the setter, and a read would find undefined where JS finds the prototype's. Names nothing up
/// the chain has read undefined either way. The other fields keep their kinds: an assignment
/// that reaches a setter adds nothing, and the instance keeps its typed layout; a definition of
/// the name (a field over a prototype's property) is an add, which moves the instance to an
/// ordinary shape then, as any add does. That is proved as an add is, under the prototype epoch:
/// the caller keeps the shape while the epoch stands.
///
/// `None` when no class of the chain declares a field (the empty shape then, as before), when a
/// proxy is on the prototype chain or when the fields are more than an instance's inline slots.
unsafe fn layout_shape(nt: Value, proto: *mut Obj, cap: u32) -> Option<*mut Shape> {
    unsafe {
        let mut chain: Vec<&[(u32, crate::vm::Ty)]> = Vec::new();
        let mut c = nt;
        // The classes `nt` extends are its constructor's prototypes, one after another, up to
        // the first that extends nothing: a base class's constructor makes the instance itself and
        // calls no other, whatever its own prototype is (`Object.setPrototypeOf(Base, Other)`).
        for _ in 0..32 {
            if !c.is_object() || (*c.ptr::<Header>()).kind != KIND_CLOSURE {
                break;
            }
            let p = (*c.ptr::<Closure>()).proto;
            if p.is_null() || (*p).flags & CLASS == 0 {
                break;
            }
            chain.push(&(*p).layout_fields);
            if (*p).flags & DERIVED == 0 {
                break;
            }
            let up = (*(*c.ptr::<Obj>()).shape).proto;
            if up.is_null() {
                break;
            }
            c = Value::object(up as *const Header);
        }
        let mut fields: Vec<(u32, crate::vm::Ty)> = Vec::new();
        for list in chain.iter().rev() {
            for &(a, k) in list.iter() {
                if !fields.iter().any(|f| f.0 == a) {
                    fields.push((a, k));
                }
            }
        }
        let mut h = proto;
        while !h.is_null() {
            if (*(h as *const Header)).kind == crate::object::KIND_PROXY {
                return None;
            }
            h = (*(*h).shape).proto;
        }
        fields.retain(|&(a, _)| crate::object::lookup(proto, a).is_none());
        if fields.is_empty() || fields.len() > MAX_LAYOUT_FIELDS {
            return None;
        }
        Some(crate::shape::layout(proto, cap.max(fields.len() as u32), &fields))
    }
}

/// `Cx::new_instance`: a builtin class's instance for the new target `nt` (undefined when the
/// native was called without `new`): of the class's own prototype `own`, unless `nt` is a subclass
/// whose `prototype` is another object.
pub(crate) unsafe fn native_instance(own: Value, nt: Value) -> Value {
    unsafe {
        if nt == Value::UNDEFINED || ((*nt.ptr::<Header>()).kind == KIND_NATIVE && (*nt.ptr::<Native>()).prototype == own) {
            return realm::new_instance(own);
        }
        let proto = prototype_of(nt);
        let r = if proto.is_object() && !realm::is_prototype(proto.ptr()) {
            new_object(proto, INSTANCE_SLOTS)
        } else {
            realm::new_instance(if proto.is_object() { proto } else { own })
        };
        decref_if_heap(proto);
        r
    }
}

/// `native_instance` for an instance that carries native data (`object::alloc_host`).
pub(crate) unsafe fn host_instance(own: Value, nt: Value, data: crate::object::HostData) -> Value {
    unsafe {
        if nt == Value::UNDEFINED || ((*nt.ptr::<Header>()).kind == KIND_NATIVE && (*nt.ptr::<Native>()).prototype == own) {
            return crate::object::alloc_host(rt::root_shape(own.ptr(), INSTANCE_SLOTS), data);
        }
        let proto = prototype_of(nt);
        let shape = if proto.is_object() && !realm::is_prototype(proto.ptr()) {
            rt::root(proto.ptr(), INSTANCE_SLOTS, RootKind::Object, true)
        } else {
            rt::root_shape(if proto.is_object() { proto.ptr() } else { own.ptr() }, INSTANCE_SLOTS)
        };
        let r = crate::object::alloc_host(shape, data);
        decref_if_heap(proto);
        r
    }
}

/// A nested `new f(...args)` with new target `nt` (all borrowed), run to its end on a
/// pseudo-frame at `top` as `Vm::call_at` runs a call: what a bound function's construction and a
/// derived class's implicit constructor do. The result (owned), or `EXCEPTION`.
///
/// ```text
/// top[0..3]   the host closure, links          (as call_at)
/// base = top + 3
/// R[0]        the object `New` makes (its save register), where `NewEnd` leaves the result
/// R[1]        f;  R[2], R[3] links;  R[4] = nt;  R[5..] the arguments
/// ```
pub(crate) unsafe fn construct_at(vm: *mut Vm, top: *mut Value, f: Value, nt: Value, args: &[Value]) -> Value {
    static mut CODE: [u32; 3] = [0, enc_abc(Op::NewEnd, 1, 0, 0), enc_abc(Op::Halt, 0, 0, 0)];
    unsafe {
        let n = args.len();
        // More than a `New` carries go as `new f(...list)` does (`Vm::call_at` likewise).
        if n > 250 {
            for v in args {
                crate::object::incref_if_heap(*v);
            }
            let list = Value::object(crate::object::new_array(args.as_ptr(), n) as *const Header);
            (*(&raw mut CODE))[0] = enc_abc(Op::NewSpread, 1, 0, 0);
            let r = (*vm).run_at(top, (&raw const CODE) as *const u32, &[Value::UNDEFINED, f, Value::UNDEFINED, Value::UNDEFINED, nt, list]);
            decref(list);
            return r;
        }
        let mut window = Vec::with_capacity(5 + n);
        window.extend_from_slice(&[Value::UNDEFINED, f, Value::UNDEFINED, Value::UNDEFINED, nt]);
        window.extend_from_slice(args);
        // The `New` is executed once, when the run starts: a nested one may rewrite B.
        (*(&raw mut CODE))[0] = enc_abc(Op::New, 1, n as u32, 0);
        (*vm).run_at(top, (&raw const CODE) as *const u32, &window)
    }
}

// ---------------------------------------------------------------------------------------------
// Bound functions

/// `target.bind(this, ...args)` (all borrowed): a bound function, whose `name` is "bound " and the
/// target's, whose `length` is the target's own `length` (when it is a number) less the bound
/// arguments, and whose prototype is the target's. `target` is callable (the builtin checked).
/// Owned, or `EXCEPTION` (asking for the target's `length` and reading it and its `name` can run
/// a proxy's trap or a getter).
pub(crate) unsafe fn bind(js: Js, target: Value, this: Value, args: &[Value]) -> Value {
    unsafe {
        let key = rt::atom_string(ATOM_LENGTH);
        let own = crate::own::has_own(js, target, key);
        decref_if_heap(key);
        let length = match own {
            Err(_) => return Value::EXCEPTION,
            Ok(false) => 0.0,
            Ok(true) => {
                let len = crate::interp::get_atom(js, target, ATOM_LENGTH);
                if len == Value::EXCEPTION {
                    return len;
                }
                let l = len.to_f64();
                decref_if_heap(len);
                match l {
                    Some(l) if l == f64::INFINITY => l,
                    Some(l) if l.is_finite() => (crate::number::to_integer_or_infinity(l) - args.len() as f64).max(0.0),
                    _ => 0.0,
                }
            }
        };
        let name = crate::interp::get_atom(js, target, ATOM_NAME);
        if name == Value::EXCEPTION {
            return name;
        }
        let text = if name.is_string() { string::to_utf8_lossy(name.ptr()) } else { String::new() };
        decref_if_heap(name);
        bound(target, this, args, rt::intern(&format!("bound {text}")), length)
    }
}

/// A bound function of `target` with `this` and `args` (all borrowed), named by the atom `name`,
/// of this `length`: `bind`'s, and a native that carries values (`Cx::function_with`). Owned.
pub(crate) unsafe fn bound(target: Value, this: Value, args: &[Value], name: u32, length: f64) -> Value {
    unsafe {
        let n = args.len();
        let b = rt::alloc_cell(BOUND_HEAD + 8 * n) as *mut Bound;
        let parent = (*(*target.ptr::<Obj>()).shape).proto;
        let shape = if parent.is_null() || parent == realm::function_prototype_obj() {
            (*rt::rt()).function_shape
        } else {
            incref(Value::object(parent as *const Header));
            rt::function_root(parent, true)
        };
        incref(target);
        incref_if_heap(this);
        b.write(Bound {
            obj: Obj { hdr: Header { rc: 1, kind: KIND_BOUND, a: 0, b: 0, c: 0 }, shape },
            extra: core::ptr::null_mut(),
            target,
            this,
            name,
            length,
            nargs: n as u32,
        });
        for (i, a) in args.iter().enumerate() {
            incref_if_heap(*a);
            *bound_args(b).add(i) = *a;
        }
        Value::object(b as *const Header)
    }
}

/// The target, `this` and the arguments of a call of the bound function `b` with `args` (the
/// bound ones first).
unsafe fn bound_call(b: *mut Bound, args: &[Value]) -> (Value, Value, Vec<Value>) {
    unsafe {
        let mut all: Vec<Value> = (0..(*b).nargs as usize).map(|i| *bound_args(b).add(i)).collect();
        all.extend_from_slice(args);
        ((*b).target, (*b).this, all)
    }
}

/// A call of the bound function in the window at `fp` with `nargs` arguments: its target called
/// with its `this` and the arguments, nested (`Js::call`) above the window, where everything is
/// dead. The result (owned), or `EXCEPTION`.
pub(crate) unsafe fn call_bound(vm: *mut Vm, fp: *mut Value, nargs: usize) -> Value {
    unsafe {
        let args = core::slice::from_raw_parts(fp.add(4), nargs);
        let (target, this, all) = bound_call((*fp).ptr(), args);
        Js { vm, top: fp.add(4 + nargs) }.call(target, this, &all)
    }
}

/// `new` of the bound function in the window at `fp`: its target constructed with the arguments,
/// and with the target as the new target where the bound function was (nested, above the window).
pub(crate) unsafe fn construct_bound(vm: *mut Vm, fp: *mut Value, nargs: usize, nt: Value) -> Value {
    unsafe {
        let args = core::slice::from_raw_parts(fp.add(4), nargs);
        let (target, _, all) = bound_call((*fp).ptr(), args);
        let nt = if nt == *fp { target } else { nt };
        construct_at(vm, fp.add(4 + nargs), target, nt, &all)
    }
}
