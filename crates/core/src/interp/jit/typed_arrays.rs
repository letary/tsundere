//! Typed arrays: the builtins compiled code makes its own calls of.

use super::*;

// ---------------------------------------------------------------------------------------------
// Typed arrays: the builtins compiled code makes its own calls of

/// The builtins whose calls compiled code makes in a form of its own (`plan::natives`), each known
/// by its `Native::f`, from the realm's tables: a callee whose `f` it is computes that builtin,
/// whatever object holds it and whatever the program did to the globals.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Builtin {
    /// `%TypedArray%.from`.
    TypedFrom,
    /// `%TypedArray%.prototype.set`.
    TypedSet,
    /// `Array.from`.
    ArrayFrom,
}

/// What the lean paths need of the realm, found once per realm: the typed arrays' classes (by
/// element type), their constructors' `Native::f`, `Array`'s and the three builtins'.
pub(super) struct Known {
    pub(super) realm: *const crate::native::Realm,
    pub(super) classes: [Option<&'static crate::native::Class>; Elem::ALL.len()],
    pub(super) ctors: [usize; Elem::ALL.len()],
    pub(super) array: usize,
    pub(super) builtins: [usize; 3],
}

pub(super) static mut KNOWN: Known = Known { realm: core::ptr::null(), classes: [None; Elem::ALL.len()], ctors: [0; Elem::ALL.len()], array: 0, builtins: [0; 3] };

/// `KNOWN` for the realm of the VM that runs.
pub(super) fn known() -> &'static Known {
    use crate::native::Global;
    unsafe {
        let realm = crate::realm::realm();
        let k = &raw mut KNOWN;
        if !core::ptr::eq((*k).realm, realm) {
            let class = |name: &str| realm.globals.iter().find_map(|g| match g {
                Global::Class(c) if c.name == name => Some(*c),
                _ => None,
            });
            let typed = realm.globals.iter().find_map(|g| match g {
                Global::Hidden("%TypedArray%", c) => Some(*c),
                _ => None,
            });
            let method = |t: &crate::native::Table, name: &str| t.methods.iter().find(|m| m.0 == name).map_or(0, |m| m.1 as usize);
            let classes = Elem::ALL.map(|e| class(e.name()));
            let array = class("Array");
            *k = Known {
                realm,
                classes,
                ctors: classes.map(|c| c.map_or(0, |c| c.constructor as usize)),
                array: array.map_or(0, |c| c.constructor as usize),
                builtins: [
                    typed.map_or(0, |c| method(c.statics, "from")),
                    typed.map_or(0, |c| method(c.prototype, "set")),
                    array.map_or(0, |c| method(c.statics, "from")),
                ],
            };
        }
        &*k
    }
}

/// The `Native::f` of `b` in the realm, if the realm has it.
pub fn builtin_function(b: Builtin) -> Option<usize> {
    let f = known().builtins[b as usize];
    (f != 0).then_some(f)
}

/// The element type of the typed arrays whose constructor's `Native::f` is `f`, if it is one of the
/// realm's.
pub fn typed_constructor_elem(f: usize) -> Option<Elem> {
    let k = known();
    Elem::ALL.into_iter().find(|e| f != 0 && k.ctors[*e as usize] == f)
}

/// The empty shape of the typed arrays of `elem`, found as the builtins find it
/// (`realm::typed_shape`).
#[inline]
pub(super) fn typed_shape(elem: Elem) -> Option<*mut rt::Shape> {
    unsafe {
        let s = *crate::realm::typed_shapes().add(elem as usize);
        if !s.is_null() {
            return Some(s);
        }
    }
    known().classes[elem as usize].map(|c| crate::realm::typed_shape(c, elem))
}

/// Where the shape of the typed arrays of `elem` is kept (null until the first was made): what
/// compiled code reads to make one inline.
pub fn typed_shape_at(elem: Elem) -> *const usize {
    unsafe { crate::realm::typed_shapes().add(elem as usize) as *const usize }
}

/// The element type of the typed arrays the native `this` makes, when it is one of the realm's
/// typed arrays' constructors.
pub(super) unsafe fn constructed(this: Value) -> Option<Elem> {
    unsafe { native_function(this).and_then(typed_constructor_elem) }
}

/// `new T(n)` (`NewSelf` of a typed array's constructor whose `Native::f` compiled code checked,
/// `elem` its element type) for an int32 `n` whose elements fit a cell (`OWN_MAX` bytes): the new
/// array (owned), as the constructor makes it; 0, with nothing done, for anything else (the VM's
/// `new`).
pub unsafe extern "C" fn typed_new(elem: u32, n: u64) -> u64 {
    unsafe {
        let Some(elem) = Elem::ALL.get(elem as usize).copied() else { return 0 };
        let n = Value(n);
        if !n.is_int() || n.as_int() < 0 || n.as_int() as usize > crate::typedarray::OWN_MAX / elem.size() {
            return 0;
        }
        let Some(shape) = typed_shape(elem) else { return 0 };
        crate::typedarray::new_own(shape, elem, n.as_int() as usize).map_or(0, |v| v.0)
    }
}

/// `T.from(source)` with one argument (the callee's `Native::f` compiled code checked to be
/// `%TypedArray%.from`): when `this` is one of the realm's typed arrays' constructors and the
/// source is read at once (`typedarray::from_numbers`: an array or a typed array of numbers whose
/// iteration runs no code), the new typed array (owned), what the builtin makes; 0, with nothing
/// done, for anything else (the call).
pub unsafe extern "C" fn typed_from(this: u64, source: u64) -> u64 {
    unsafe {
        let Some(elem) = constructed(Value(this)) else { return 0 };
        let Some(shape) = typed_shape(elem) else { return 0 };
        crate::typedarray::from_numbers(shape, elem, Value(source), true).map_or(0, |v| v.0)
    }
}

/// `t.set(source)` with one argument (the callee's `Native::f` compiled code checked): when `t` is
/// a typed array and the source an array without holes or a typed array of its content type that
/// fits it (`typedarray::storable`), the elements converted at once (`Cx::set_from`), and 1; 0,
/// with nothing done, for anything else (the call, which raises what it raises).
pub unsafe extern "C" fn typed_set(this: u64, source: u64) -> u32 {
    unsafe {
        let Some(t) = crate::typedarray::as_typed(Value(this)) else { return 0 };
        let Some(src) = crate::typedarray::source_of(Value(source)) else { return 0 };
        if src.len() > (*t).len as usize || !crate::typedarray::storable(crate::typedarray::elem_of(t), src) {
            return 0;
        }
        crate::typedarray::store_source(t, 0, src) as u32
    }
}

/// `Array.from(source)` with one argument (the callee's `Native::f` compiled code checked): when
/// `this` is the realm's `Array` and the source a typed array whose iteration runs no code, the
/// new array of its elements (owned, `typedarray::to_array`); 0, with nothing done, for anything
/// else (the call).
pub unsafe extern "C" fn array_from(this: u64, source: u64) -> u64 {
    unsafe {
        let array = known().array;
        if array == 0 || native_function(Value(this)) != Some(array) {
            return 0;
        }
        crate::typedarray::to_array(Value(source)).map_or(0, |v| v.0)
    }
}

/// The value module slot `slot` of `p`'s module holds now (borrowed): what a `GetMod` of it reads
/// when compiled code is made (`plan::natives` looks at a callee's to know what a call is likely to
/// be; the call tests it again).
pub fn module_slot_value(p: &Proto, slot: usize) -> Value {
    unsafe { *module_slots(p).add(slot) }
}

/// The function of `v`, when it is a closure (the planner's hint of what a call will run).
///
/// # Safety
///
/// `v` is a live value.
pub unsafe fn closure_function(v: Value) -> Option<*const Proto> {
    unsafe { (v.is_object() && (*v.ptr::<Header>()).kind == KIND_CLOSURE).then(|| (*v.ptr::<Closure>()).proto).filter(|p| !p.is_null()) }
}

/// The `Native::f` of `v`, when it is a native function.
///
/// # Safety
///
/// `v` is a live value.
pub unsafe fn native_function(v: Value) -> Option<usize> {
    unsafe { (v.is_object() && (*v.ptr::<Header>()).kind == KIND_NATIVE).then(|| (*v.ptr::<Native>()).f as usize) }
}

/// The function of the realm's `Math` table under `name`, as a native's `Native::f` holds it (what
/// compiled code compares a callee's with): a native whose `f` it is computes that function,
/// whatever object holds it and whatever the program did to `Math`.
pub fn math_function(name: &str) -> Option<usize> {
    crate::realm::realm().globals.iter().find_map(|g| match g {
        crate::native::Global::Object("Math", t) => t.methods.iter().find(|m| m.0 == name).map(|m| m.1 as usize),
        _ => None,
    })
}
