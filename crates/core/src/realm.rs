//! The objects a program starts with, made from the realm the embedder passes to `Vm::new`
//! (`native::Realm`, which the builtins crate defines with tables): the prototypes the VM needs
//! (`Intrinsic`), every class's prototype, and the global bindings (the first module slots).
//!
//! The prototypes are process-wide, like the shapes that point at them: made by `Vm::new`,
//! released when the VM is dropped, so that the count balance at the end of a run sees nothing
//! live. The objects that inherit from one of them do not count it (shape.rs: only a
//! prototype of the program's own is counted), so these statics are what keeps every realm
//! prototype alive while objects use it.
//!
//! `Object.prototype` and `Function.prototype` come first (each is optional in a realm): every
//! other prototype, every plain object the program makes (`Runtime::object_proto`, an object
//! literal's shape once its module is loaded: `vm.rs`) and every function inherits from them,
//! their own methods included, so both are made empty, then given their properties.
//! `Function.prototype` is a function, as in JS (`typeof` "function", callable, returning
//! undefined), not a constructor.
//!
//! Everything a builtin's table puts on an object is non-enumerable, as JS has it: a hidden
//! property (`shape::HIDDEN`). A class's statics are the constructor's own hidden properties, and
//! its prototype's `constructor` is the constructor (of the first module, which makes the
//! globals: one VM runs one program).

use crate::error::{KINDS, Kind};
use crate::native::{Args, Class, Cx, Global, Handle, Intrinsic, Realm, Table, Throw};
use crate::object::{Header, KIND_OBJECT, OBJECT_HEAD, Obj, Object, decref, decref_if_heap, inline_slots, new_accessor, slot_value};
use crate::property::{Def, define, slot_ptr};
use crate::rt::{self, ACCESSOR, ATOM_CONSTRUCTOR, ATOM_MESSAGE, FIXED, HIDDEN, READONLY, Shape, intern, root_shape};
use crate::string;
use crate::value::Value;
use crate::vm::{new_constructor, new_native};

/// The inline slots of a new instance (`Cx::new_instance`) and of an error the VM makes: room for
/// what a constructor sets (an error's `message`) without an overflow array.
pub(crate) const INSTANCE_SLOTS: u32 = 4;

/// The mark of each context's `Error.prototype` (its `hdr.c`, which a plain object does not
/// use otherwise): what makes an object an error in every context (`error::is_error_object`).
pub(crate) const ERROR_PROTOTYPE: u8 = 1;

/// The mark of each context's `Object.prototype` (its `hdr.c`): where JS has the `__proto__`
/// accessor, which no slot holds (`interp/props.rs`, "`__proto__`").
pub(crate) const OBJECT_PROTOTYPE: u8 = 2;

/// Whether an `Object.prototype` of some context is `o` or on its prototype chain: where a
/// lookup of `__proto__` that found no property of that name meets JS's accessor.
pub(crate) unsafe fn inherits_object_prototype(o: *const Obj) -> bool {
    unsafe {
        let mut p = o;
        while !p.is_null() {
            if (*p).hdr.kind == KIND_OBJECT && (*p).hdr.c == OBJECT_PROTOTYPE {
                return true;
            }
            p = (*(*p).shape).proto;
        }
        false
    }
}

/// Where the optional intrinsics start: after the arrays', strings', numbers' and booleans'
/// prototypes and one per error kind (the optional kinds' among them).
const OPTIONAL: usize = 4 + KINDS;

/// The prototypes of arrays, strings, numbers, booleans and of each error kind, then the
/// twenty-one optional ones (`ObjectPrototype`, `FunctionPrototype`, `SymbolPrototype`, the eight
/// iterator prototypes, `GeneratorPrototype`, `TypedArrayPrototype`, the three of generator and
/// async functions, the async iterators' three, `ArrayBufferPrototype`, `BigIntPrototype`).
const INTRINSICS: usize = OPTIONAL + 21;

pub(crate) struct State {
    realm: Option<&'static Realm>,
    /// Each intrinsic's prototype, by `index` (borrowed from `owned`).
    intrinsics: [Value; INTRINSICS],
    /// Every prototype made from the realm, one count each.
    owned: Vec<Value>,
    /// Each class's prototype (borrowed), by the class's address, and whether its table has a
    /// `@@toPrimitive` (`class_entry`).
    classes: Vec<(*const Class, Value, bool)>,
    /// The shapes of an error of each kind: fresh, and with its own (hidden) `message`.
    error_shapes: [(*mut Shape, *mut Shape); KINDS],
    /// `Array.prototype[Symbol.iterator]` and `String.prototype[Symbol.iterator]` as the realm
    /// made them (a count each; undefined in a realm without them): `builtin_iterator`.
    iterators: [Value; 2],
    /// The generator prototype's `next` as the realm made it (a count; undefined without one):
    /// `builtin_generator_next`.
    generator_next: Value,
    /// `Function.prototype[Symbol.hasInstance]` as the realm made it (a count; undefined in a
    /// realm without it): `builtin_has_instance`.
    has_instance: Value,
    /// `%TypedArray%.prototype[Symbol.iterator]` and `%ArrayIteratorPrototype%.next` as the realm
    /// made them (a count each; undefined in a realm without them): `plain_iteration`.
    typed_iterator: Value,
    array_next: Value,
    /// The empty shape of the typed arrays of each element type (`Elem` order), whose prototype is
    /// the realm's class of that type: found once (`typed_shape`), read by compiled code too.
    typed_shapes: [*mut Shape; crate::typedarray::Elem::ALL.len()],
    /// The global object, made with the globals (a count; undefined until then).
    global_this: Value,
    /// The values of the global bindings (counts), made when first asked for (`globals`).
    globals: Vec<Value>,
    /// The shape of `{ value, done }`, what every builtin iterator's `next` returns
    /// (`iter_result_shape`).
    iter_result: *mut Shape,
    /// The empty shape of an object with no inline slots whose prototype is each intrinsic, by
    /// `index`, once one was made (`intrinsic_root`); null before.
    intrinsic_roots: [*mut Shape; INTRINSICS],
    /// `Array.prototype`'s shape when `plain_array_walk` last looked, and where it held
    /// `[Symbol.iterator]` as a data property then (null: it held none, or no shape was seen).
    array_iterator_at: (*const Shape, *const Value),
    /// The empty shapes of generator functions, async functions and async generator functions
    /// (`function_shape_for`): null where the realm has no prototype for them.
    fn_shapes: [*mut Shape; 3],
    /// What a `MathF` instruction proves its call against (`interp/math.rs`): made with the
    /// globals, empty without them.
    pub(crate) math: crate::interp::math::Table,
    /// What a `StrCodeAt` instruction proves its call against (`interp/strcode.rs`): made with
    /// the globals, empty without them.
    pub(crate) strcode: crate::interp::strcode::Table,
}

impl State {
    /// No realm: what the state is while no VM exists, and the place of a context's state while
    /// that context is the current one (`context.rs`).
    pub(crate) const EMPTY: State = State {
        realm: None,
        intrinsics: [Value::UNDEFINED; INTRINSICS],
        owned: Vec::new(),
        classes: Vec::new(),
        error_shapes: [(core::ptr::null_mut(), core::ptr::null_mut()); KINDS],
        iterators: [Value::UNDEFINED; 2],
        generator_next: Value::UNDEFINED,
        has_instance: Value::UNDEFINED,
        typed_iterator: Value::UNDEFINED,
        array_next: Value::UNDEFINED,
        typed_shapes: [core::ptr::null_mut(); crate::typedarray::Elem::ALL.len()],
        global_this: Value::UNDEFINED,
        globals: Vec::new(),
        iter_result: core::ptr::null_mut(),
        intrinsic_roots: [core::ptr::null_mut(); INTRINSICS],
        array_iterator_at: (core::ptr::null(), core::ptr::null()),
        fn_shapes: [core::ptr::null_mut(); 3],
        math: crate::interp::math::Table::EMPTY,
        strcode: crate::interp::strcode::Table::EMPTY,
    };

    /// Drops the global bindings and the global object: a context the host has freed
    /// (`Vm::free_context`). They are counts, so what else holds them keeps them. So are the
    /// builtin functions the state remembers to know them by (the iterators, a generator's
    /// `next`, `hasInstance`): forgotten, a fast path that asks about them takes the general one.
    pub(crate) fn release_globals(&mut self) {
        self.math = crate::interp::math::Table::EMPTY;
        unsafe {
            self.strcode.release();
            decref_if_heap(core::mem::replace(&mut self.global_this, Value::UNDEFINED));
            for v in core::mem::take(&mut self.globals) {
                decref_if_heap(v);
            }
            for f in core::mem::replace(&mut self.iterators, [Value::UNDEFINED; 2]) {
                decref_if_heap(f);
            }
            decref_if_heap(core::mem::replace(&mut self.generator_next, Value::UNDEFINED));
            decref_if_heap(core::mem::replace(&mut self.has_instance, Value::UNDEFINED));
            decref_if_heap(core::mem::replace(&mut self.typed_iterator, Value::UNDEFINED));
            decref_if_heap(core::mem::replace(&mut self.array_next, Value::UNDEFINED));
        }
    }

    /// The global object (borrowed) of a context that is not the current one (`global_this` is the
    /// current one's): undefined after `release_globals`.
    pub(crate) fn global_this(&self) -> Value {
        self.global_this
    }

    /// The prototypes made from the realm, a count each: all the state still holds of a freed
    /// context (`gc.rs`).
    pub(crate) fn owned(&self) -> &[Value] {
        &self.owned
    }

    /// Gives up the prototypes (the counts are the caller's) and everything else: the state of
    /// a context the collector found dead.
    pub(crate) fn take_owned(&mut self) -> Vec<Value> {
        let owned = core::mem::take(&mut self.owned);
        *self = State::EMPTY;
        owned
    }
}

/// The current context's state (`context.rs` swaps another's in).
static mut STATE: State = State::EMPTY;

/// The current context's state, for `context.rs` to exchange with another's.
pub(crate) fn state() -> *mut State {
    &raw mut STATE
}

fn index(i: Intrinsic) -> usize {
    match i {
        Intrinsic::ArrayPrototype => 0,
        Intrinsic::StringPrototype => 1,
        Intrinsic::ErrorPrototype(k) => 2 + k as usize,
        Intrinsic::NumberPrototype => 2 + KINDS,
        Intrinsic::BooleanPrototype => 3 + KINDS,
        Intrinsic::ObjectPrototype => OPTIONAL,
        Intrinsic::FunctionPrototype => OPTIONAL + 1,
        Intrinsic::SymbolPrototype => OPTIONAL + 2,
        Intrinsic::IteratorPrototype => OPTIONAL + 3,
        Intrinsic::ArrayIteratorPrototype => OPTIONAL + 4,
        Intrinsic::StringIteratorPrototype => OPTIONAL + 5,
        Intrinsic::GeneratorPrototype => OPTIONAL + 6,
        Intrinsic::MapIteratorPrototype => OPTIONAL + 7,
        Intrinsic::SetIteratorPrototype => OPTIONAL + 8,
        Intrinsic::RegExpStringIteratorPrototype => OPTIONAL + 9,
        Intrinsic::TypedArrayPrototype => OPTIONAL + 10,
        Intrinsic::IteratorHelperPrototype => OPTIONAL + 11,
        Intrinsic::WrapForValidIteratorPrototype => OPTIONAL + 12,
        Intrinsic::GeneratorFunctionPrototype => OPTIONAL + 13,
        Intrinsic::AsyncFunctionPrototype => OPTIONAL + 14,
        Intrinsic::AsyncGeneratorFunctionPrototype => OPTIONAL + 15,
        Intrinsic::AsyncIteratorPrototype => OPTIONAL + 16,
        Intrinsic::AsyncGeneratorPrototype => OPTIONAL + 17,
        Intrinsic::AsyncFromSyncIteratorPrototype => OPTIONAL + 18,
        Intrinsic::ArrayBufferPrototype => OPTIONAL + 19,
        Intrinsic::BigIntPrototype => OPTIONAL + 20,
    }
}

/// Records the prototype `p` of the intrinsic `i`. A slot holds one intrinsic: a second one in
/// it (two variants that `index` maps alike) is the VM's bug, caught at every start.
unsafe fn set_intrinsic(st: *mut State, i: Intrinsic, p: Value) {
    unsafe {
        let slot = &mut (*st).intrinsics[index(i)];
        assert!(*slot == Value::UNDEFINED || *slot == p, "the intrinsics' slot of {i:?} is taken");
        *slot = p;
    }
}

/// The intrinsic's prototype (borrowed), undefined when there is none yet.
fn intrinsic(i: Intrinsic) -> Value {
    unsafe { (*(&raw const STATE)).intrinsics[index(i)] }
}

/// An intrinsic as a pointer, null when the realm has none (or no VM exists).
fn intrinsic_obj(i: Intrinsic) -> *mut Obj {
    let p = intrinsic(i);
    if p.is_object() { p.ptr() } else { core::ptr::null_mut() }
}

/// Makes the prototypes from the realm (`Vm::new`): `Object.prototype` and `Function.prototype`,
/// the other `prototypes` entries, then each class's in the order of the globals. A class's
/// `extends` must name an intrinsic made before it, and every required intrinsic must be made: a
/// realm that breaks either is the embedder's error (a panic).
pub(crate) fn init(realm: &'static Realm) {
    unsafe {
        let st = &raw mut STATE;
        let hooks = (*rt::rt()).hooks;
        (*st).realm = Some(realm);
        let classes = || realm.globals.iter().filter_map(Global::class);
        let object_class = classes().find(|c| c.intrinsic == Some(Intrinsic::ObjectPrototype));
        let function_table = realm.prototypes.iter().find(|(i, _)| *i == Intrinsic::FunctionPrototype).map(|(_, t)| *t);
        // The two roots, empty, so that what is made from here on inherits from them.
        let op = object_class.map(|c| blank_table_object(c.prototype, core::ptr::null_mut()));
        let op_ptr = op.map_or(core::ptr::null_mut(), |p| p.ptr::<Obj>());
        if !op_ptr.is_null() {
            (*op_ptr).hdr.c = OBJECT_PROTOTYPE;
        }
        (*rt::rt()).object_proto = op_ptr;
        let fp = function_table.map(|_| {
            let f = new_native("", function_prototype, 0);
            (*f.ptr::<Obj>()).shape = rt::function_root(op_ptr, false);
            f
        });
        (*rt::rt()).function_shape = rt::function_root(fp.map_or(core::ptr::null_mut(), |p| p.ptr()), false);
        if let (Some(p), Some(c)) = (op, object_class) {
            fill_table_object(p, c.prototype);
            (*st).owned.push(p);
            set_intrinsic(st, Intrinsic::ObjectPrototype, p);
        }
        if let (Some(f), Some(t)) = (fp, function_table) {
            define_hidden_values(f, t);
            (*st).owned.push(f);
            set_intrinsic(st, Intrinsic::FunctionPrototype, f);
        }
        for (i, t) in realm.prototypes {
            if *i == Intrinsic::FunctionPrototype {
                continue;
            }
            let parent = match i.parent() {
                Some(p) => {
                    let p = intrinsic(p);
                    assert!(p.is_object(), "the realm's {i:?} needs {:?} before it", i.parent());
                    p.ptr()
                }
                None => op_ptr,
            };
            let p = table_object(t, parent);
            (*st).owned.push(p);
            set_intrinsic(st, *i, p);
        }
        for c in classes() {
            // A class whose prototype is an intrinsic made above (a root: `Object`, `Function`;
            // a `prototypes` entry: `Iterator`) takes that one.
            let root = c.intrinsic.map(intrinsic).filter(|p| p.is_object());
            let p = if let Some(root) = root {
                root
            } else {
                let parent = match c.extends {
                    Some(i) => {
                        let p = intrinsic(i);
                        assert!(p.is_object(), "the realm's class {} extends {i:?}, which is not made before it", c.name);
                        p.ptr()
                    }
                    None => op_ptr,
                };
                let p = table_object(c.prototype, parent);
                (*st).owned.push(p);
                p
            };
            let converts = c.prototype.methods.iter().any(|(name, ..)| *name == "@@toPrimitive");
            (*st).classes.push((c as *const Class, p, converts));
            if let Some(i) = c.intrinsic {
                set_intrinsic(st, i, p);
            }
        }
        for i in Intrinsic::ALL {
            assert!(intrinsic(i).is_object(), "the realm has no {i:?}");
        }
        let ep = intrinsic_obj(Intrinsic::ErrorPrototype(Kind::Error));
        if !ep.is_null() && (*ep).hdr.kind == KIND_OBJECT {
            (*ep).hdr.c = ERROR_PROTOTYPE;
        }
        (*rt::rt()).array_shape = root_shape(intrinsic(Intrinsic::ArrayPrototype).ptr(), 0);
        for k in Kind::ALL {
            // An optional kind the realm has no prototype for keeps no shapes (`error_shape`).
            let proto = intrinsic(Intrinsic::ErrorPrototype(k));
            if !proto.is_object() {
                continue;
            }
            let root = root_shape(proto.ptr(), INSTANCE_SLOTS);
            (*st).error_shapes[k as usize] = (root, Shape::child_with(root, ATOM_MESSAGE, HIDDEN));
        }
        for (i, proto) in [Intrinsic::ArrayPrototype, Intrinsic::StringPrototype].into_iter().enumerate() {
            (*st).iterators[i] = own_value(intrinsic(proto).ptr(), rt::SYM_ITERATOR);
        }
        let fp = intrinsic_obj(Intrinsic::FunctionPrototype);
        if !fp.is_null() {
            (*st).has_instance = own_value(fp, rt::SYM_HAS_INSTANCE);
        }
        let gp = intrinsic_obj(Intrinsic::GeneratorPrototype);
        if !gp.is_null() {
            (*st).generator_next = own_value(gp, rt::ATOM_NEXT);
        }
        let tp = intrinsic_obj(Intrinsic::TypedArrayPrototype);
        if !tp.is_null() {
            (*st).typed_iterator = own_value(tp, rt::SYM_ITERATOR);
        }
        let ip = intrinsic_obj(Intrinsic::ArrayIteratorPrototype);
        if !ip.is_null() {
            (*st).array_next = own_value(ip, rt::ATOM_NEXT);
        }
        (*st).iter_result = rt::object_shape(op_ptr, &[rt::ATOM_VALUE, rt::ATOM_DONE]);
        mark_quick(st);
        // A generator function's prototype and the prototype of its generators name each other:
        // `prototype` one way, `constructor` the other, both read-only (as JS has them).
        for (f, p) in [
            (Intrinsic::GeneratorFunctionPrototype, Intrinsic::GeneratorPrototype),
            (Intrinsic::AsyncGeneratorFunctionPrototype, Intrinsic::AsyncGeneratorPrototype),
        ] {
            let (fo, po) = (intrinsic_obj(f), intrinsic_obj(p));
            if !fo.is_null() && !po.is_null() {
                define(fo, rt::ATOM_PROTOTYPE, intrinsic(p), Def::Data, HIDDEN | READONLY);
                define(po, ATOM_CONSTRUCTOR, intrinsic(f), Def::Data, HIDDEN | READONLY);
            }
        }
        // Their constructors (%GeneratorFunction%, ...), which no global names: each is reached
        // as its prototype's `constructor`, and does what `Function` does (it would make a
        // function from source text).
        if let Some(function) = classes().find(|c| c.intrinsic == Some(Intrinsic::FunctionPrototype)) {
            for (i, name) in [
                (Intrinsic::GeneratorFunctionPrototype, "GeneratorFunction"),
                (Intrinsic::AsyncFunctionPrototype, "AsyncFunction"),
                (Intrinsic::AsyncGeneratorFunctionPrototype, "AsyncGeneratorFunction"),
            ] {
                let p = intrinsic_obj(i);
                if !p.is_null() {
                    let c = new_constructor(name, function.constructor, function.length, intrinsic(i));
                    define(p, ATOM_CONSTRUCTOR, c, Def::Data, HIDDEN | READONLY);
                    decref(c);
                }
            }
        }
        for (j, i) in [Intrinsic::GeneratorFunctionPrototype, Intrinsic::AsyncFunctionPrototype, Intrinsic::AsyncGeneratorFunctionPrototype]
            .into_iter()
            .enumerate()
        {
            let p = intrinsic_obj(i);
            (*st).fn_shapes[j] = if p.is_null() { core::ptr::null_mut() } else { rt::function_root(p, false) };
        }
        // What the realm defined is not the program's (`Runtime::hooks`): the flags are what
        // they were before (what the programs of the contexts made so far have set).
        (*rt::rt()).hooks = hooks;
    }
}

/// Marks the natives the interpreter may run in place of a call (`Native`'s `hdr.c`,
/// `object::QUICK_*`, `interp/collections.rs`): `get` and `has` of the prototype of the class named
/// `Map`, `has` of `Set`'s, `next` of %MapIteratorPrototype% and %SetIteratorPrototype%, each when
/// it is a data property whose value is a builtin. The mark is on the function object, so it is
/// what a call site finds whatever reads it, and a program that puts another function there
/// calls that one.
unsafe fn mark_quick(st: *mut State) {
    unsafe {
        let mark = |o: *mut Obj, key: u32, quick: u8| {
            if o.is_null() {
                return;
            }
            let v = own_value(o, key);
            if v.is_object() && (*v.ptr::<Header>()).kind == crate::object::KIND_NATIVE && (*v.ptr::<crate::object::Native>()).host.is_null() {
                (*v.ptr::<Header>()).c = quick;
            }
            decref_if_heap(v);
        };
        let proto = |name: &str| match (*st).classes.iter().find(|(c, ..)| (**c).name == name) {
            Some((_, p, _)) if p.is_object() => p.ptr::<Obj>(),
            _ => core::ptr::null_mut(),
        };
        use crate::object::{QUICK_MAP_GET, QUICK_MAP_HAS, QUICK_MAP_NEXT, QUICK_SET_HAS, QUICK_SET_NEXT};
        mark(proto("Map"), intern("get"), QUICK_MAP_GET);
        mark(proto("Map"), intern("has"), QUICK_MAP_HAS);
        mark(proto("Set"), intern("has"), QUICK_SET_HAS);
        mark(intrinsic_obj(Intrinsic::MapIteratorPrototype), rt::ATOM_NEXT, QUICK_MAP_NEXT);
        mark(intrinsic_obj(Intrinsic::SetIteratorPrototype), rt::ATOM_NEXT, QUICK_SET_NEXT);
    }
}

/// The value of `o`'s own data property `key` with a count, undefined when it has none.
unsafe fn own_value(o: *mut Obj, key: u32) -> Value {
    unsafe {
        match (*(*o).shape).find(key) {
            Some(slot) => {
                let v = *slot_ptr(o, slot);
                crate::object::incref_if_heap(v);
                v
            }
            None => Value::UNDEFINED,
        }
    }
}

/// Drops the prototypes: the end of a run (dropping the VM). Nothing runs after it. Each
/// prototype's `constructor` is cleared first: it and the constructor's `prototype` hold each
/// other.
pub(crate) fn release() {
    unsafe {
        let st = &raw mut STATE;
        let owned = core::mem::take(&mut (*st).owned);
        // What the instructions knew the realm's functions by: the objects go.
        (*st).math = crate::interp::math::Table::EMPTY;
        (*st).strcode.release();
        for f in core::mem::replace(&mut (*st).iterators, [Value::UNDEFINED; 2]) {
            decref_if_heap(f);
        }
        decref_if_heap(core::mem::replace(&mut (*st).generator_next, Value::UNDEFINED));
        decref_if_heap(core::mem::replace(&mut (*st).has_instance, Value::UNDEFINED));
        decref_if_heap(core::mem::replace(&mut (*st).typed_iterator, Value::UNDEFINED));
        decref_if_heap(core::mem::replace(&mut (*st).array_next, Value::UNDEFINED));
        (*st).typed_shapes = [core::ptr::null_mut(); crate::typedarray::Elem::ALL.len()];
        decref_if_heap(core::mem::replace(&mut (*st).global_this, Value::UNDEFINED));
        for v in core::mem::take(&mut (*st).globals) {
            decref_if_heap(v);
        }
        (*st).classes.clear();
        (*st).intrinsics = [Value::UNDEFINED; INTRINSICS];
        (*st).error_shapes = [(core::ptr::null_mut(), core::ptr::null_mut()); KINDS];
        (*st).iter_result = core::ptr::null_mut();
        (*st).intrinsic_roots = [core::ptr::null_mut(); INTRINSICS];
        (*st).array_iterator_at = (core::ptr::null(), core::ptr::null());
        (*st).fn_shapes = [core::ptr::null_mut(); 3];
        (*st).realm = None;
        (*rt::rt()).array_shape = core::ptr::null_mut();
        (*rt::rt()).function_shape = core::ptr::null_mut();
        (*rt::rt()).object_proto = core::ptr::null_mut();
        for p in &owned {
            let o = p.ptr::<Obj>();
            if let Some(slot) = (*(*o).shape).find(ATOM_CONSTRUCTOR) {
                let v = core::mem::replace(&mut *slot_ptr(o, slot), Value::UNDEFINED);
                decref_if_heap(v);
            }
        }
        for p in owned {
            decref(p);
        }
    }
}

/// What a generator function's `prototype` inherits from; null in a realm without it.
pub(crate) fn generator_prototype() -> *mut Obj {
    intrinsic_obj(Intrinsic::GeneratorPrototype)
}

/// What an async generator function's `prototype` inherits from; null in a realm without it.
pub(crate) fn async_generator_prototype() -> *mut Obj {
    intrinsic_obj(Intrinsic::AsyncGeneratorPrototype)
}

/// The empty shape of a function whose `Proto::flags` say it is a generator function, an async
/// function or an async generator function (`func::GENERATOR`, `func::ASYNC`): inheriting from
/// %GeneratorFunction.prototype% and its kin. Null for any other function, or where the realm
/// has none: the function then has `Function.prototype`'s.
#[inline(always)]
pub(crate) fn function_shape_for(flags: u8) -> *mut Shape {
    use crate::func::{ASYNC, GENERATOR};
    let j = match (flags & GENERATOR != 0, flags & ASYNC != 0) {
        (true, false) => 0,
        (false, true) => 1,
        (true, true) => 2,
        (false, false) => return core::ptr::null_mut(),
    };
    unsafe { (*(&raw const STATE)).fn_shapes[j] }
}

/// Whether `method`, what `x[Symbol.iterator]` gave for an array (`string` false) or a string, is
/// the one the realm made (or there is none in the realm): then iterating `x` is the VM's own
/// walk over its elements or code points, with no iterator object (`interp::iter`).
pub(crate) fn builtin_iterator(method: Value, string: bool) -> bool {
    unsafe { method == (*(&raw const STATE)).iterators[string as usize] }
}

/// Whether an array with no property of its own (`Runtime::array_shape`'s) is iterated by the
/// VM's walk (`interp::iter`'s `walks`): the `[Symbol.iterator]` its lookup finds, a data property
/// of `Array.prototype`, is the realm's. That lookup, for the arrays a loop takes apart most
/// (`[k, v]` of each step: `IterNextPair`), at the price of a compare of `Array.prototype`'s shape
/// with the one seen last and of the slot's value with the realm's; the slot is found again when
/// the shape is another (a dictionary's is found every time: it changes in place).
pub(crate) unsafe fn plain_array_walk() -> bool {
    unsafe {
        let st = &raw mut STATE;
        let want = (*st).iterators[0];
        let proto = intrinsic_obj(Intrinsic::ArrayPrototype);
        if !want.is_object() || proto.is_null() {
            return false;
        }
        let shape = (*proto).shape;
        if shape as *const Shape != (*st).array_iterator_at.0 || (*shape).dict {
            let slot = match (*shape).find(rt::SYM_ITERATOR) {
                Some(s) if !(*shape).is_accessor(s) => slot_ptr(proto, s) as *const Value,
                _ => core::ptr::null(),
            };
            (*st).array_iterator_at = (shape, slot);
        }
        let slot = (*st).array_iterator_at.1;
        !slot.is_null() && *slot == want
    }
}

/// Whether iterating `x`, an array or a typed array, is reading its elements from the first to
/// its length with no code of the program run, as the realm's iterator does: the
/// `[Symbol.iterator]` its lookup finds (no accessor) is the realm's (`Array.prototype.values`,
/// `%TypedArray%.prototype.values`), and so is `%ArrayIteratorPrototype%.next`, which that
/// iterator's steps call. The condition of every path that reads an iterable array at once
/// (`TypedArray.from`, `Array.from` of a typed array, a spread of one). Nothing is called or
/// counted: a lookup of each.
pub(crate) unsafe fn plain_iteration(x: Value) -> bool {
    unsafe {
        if !x.is_object() {
            return false;
        }
        let st = &raw const STATE;
        let kind = (*x.ptr::<Header>()).kind;
        let want = if kind == crate::object::KIND_ARRAY {
            (*st).iterators[0]
        } else if kind == crate::typedarray::KIND_TYPED {
            (*st).typed_iterator
        } else {
            return false;
        };
        let found = |holder: *mut Obj, key: u32| match crate::object::lookup(holder, key) {
            Some((h, slot)) if !(*(*h).shape).is_accessor(slot) => slot_value(h, slot),
            _ => Value::UNDEFINED,
        };
        let next = (*st).array_next;
        want.is_object()
            && next.is_object()
            && found(x.ptr(), rt::SYM_ITERATOR) == want
            && found(intrinsic_obj(Intrinsic::ArrayIteratorPrototype), rt::ATOM_NEXT) == next
    }
}

/// The empty shape of the typed arrays of `elem`, instances of `class` (the realm's class of that
/// element type, whose prototype is theirs): found once per context, then read from the state.
/// Only the class of the element type's name is kept there (what compiled code reads); another
/// class is looked up each time.
pub(crate) fn typed_shape(class: &Class, elem: crate::typedarray::Elem) -> *mut Shape {
    unsafe {
        let slot = &raw mut (*(&raw mut STATE)).typed_shapes[elem as usize];
        let own = class.name == elem.name();
        if !own || (*slot).is_null() {
            let (proto, _) = class_entry(class).unwrap_or_else(|| panic!("class {} is not in the realm", class.name));
            let shape = root_shape(proto.ptr(), 0);
            if !own {
                return shape;
            }
            *slot = shape;
        }
        *slot
    }
}

/// Where the state keeps the typed arrays' shapes (`typed_shape`): compiled code reads an element
/// type's there (null until a typed array of that type was made the VM's way).
#[cfg(feature = "jit")]
pub(crate) fn typed_shapes() -> *const *mut Shape {
    typed_shapes_of()
}

/// `typed_shapes`, for a host's typed arrays (`host::typed_array_copy`), with or without the JIT.
#[inline(always)]
pub(crate) fn typed_shapes_of() -> *const *mut Shape {
    unsafe { (&raw const (*(&raw const STATE)).typed_shapes) as *const *mut Shape }
}

/// Whether `method`, an iterator's `next`, is the generator prototype's as the realm made it:
/// then stepping a generator is resuming it, with no call and no result object (`interp::iter`).
pub(crate) fn builtin_generator_next(method: Value) -> bool {
    unsafe { method.is_object() && method == (*(&raw const STATE)).generator_next }
}

/// Whether `method`, what `f[Symbol.hasInstance]` gave, is `Function.prototype`'s as the realm
/// made it: then `instanceof` is the ordinary check, without a call (`error::instance_of`).
pub(crate) fn builtin_has_instance(method: Value) -> bool {
    unsafe { method == (*(&raw const STATE)).has_instance }
}

/// The global object (borrowed), undefined in a realm without one or before its first module.
pub(crate) fn global_this() -> Value {
    unsafe { (*(&raw const STATE)).global_this }
}

/// The key a builtin's table gives a property under `name`: `@@iterator` and the other
/// well-known symbols by that spelling, any other name's atom.
pub(crate) fn table_key(name: &str) -> u32 {
    match name {
        "@@iterator" => rt::SYM_ITERATOR,
        "@@asyncIterator" => rt::SYM_ASYNC_ITERATOR,
        "@@hasInstance" => rt::SYM_HAS_INSTANCE,
        "@@toPrimitive" => rt::SYM_TO_PRIMITIVE,
        "@@toStringTag" => rt::SYM_TO_STRING_TAG,
        "@@match" => rt::SYM_MATCH,
        "@@matchAll" => rt::SYM_MATCH_ALL,
        "@@replace" => rt::SYM_REPLACE,
        "@@search" => rt::SYM_SEARCH,
        "@@split" => rt::SYM_SPLIT,
        "@@species" => rt::SYM_SPECIES,
        "@@isConcatSpreadable" => rt::SYM_IS_CONCAT_SPREADABLE,
        "@@unscopables" => rt::SYM_UNSCOPABLES,
        _ => intern(name),
    }
}

/// The flags of a table's property `name`: hidden, and read-only under the well-known symbols
/// JS makes non-writable (the ones that change an operation, which `Runtime::hooks` relies on
/// not being replaced by assignment, and `@@toStringTag`; `@@hasInstance` not configurable
/// either); an accessor's when it is a getter; a number's (`Math.PI`, `Number.EPSILON`) neither
/// writable nor configurable, as JS has them.
fn table_flags(name: &str, getter: bool) -> u8 {
    match name {
        _ if getter => ACCESSOR | HIDDEN,
        "@@hasInstance" => HIDDEN | READONLY | FIXED,
        "@@toPrimitive" | "@@toStringTag" => HIDDEN | READONLY,
        _ => HIDDEN,
    }
}

/// The flags of a table's number-valued property.
const CONSTANT: u8 = HIDDEN | READONLY | FIXED;

/// The `name` of a table's function: `[Symbol.iterator]` for `@@iterator`, the entry's name
/// otherwise.
fn function_name(name: &str) -> String {
    match name.strip_prefix("@@") {
        Some(sym) => format!("[Symbol.{sym}]"),
        None => name.to_string(),
    }
}

/// `String.prototype`, where a property read on a string looks after its own properties (its
/// units and `length`); null outside a VM's life.
#[inline(always)]
pub(crate) fn string_prototype() -> *mut Obj {
    intrinsic_obj(Intrinsic::StringPrototype)
}

/// `Number.prototype`, where a property read on a number looks; null outside a VM's life.
#[inline(always)]
pub(crate) fn number_prototype() -> *mut Obj {
    intrinsic_obj(Intrinsic::NumberPrototype)
}

/// `Number.prototype`, `Boolean.prototype`, `Symbol.prototype` or `BigInt.prototype` for a number,
/// a boolean, a symbol or a BigInt `x`: where a property read on it looks; null outside a VM's
/// life, and for a symbol or a BigInt in a realm without `Symbol` or `BigInt`.
pub(crate) fn number_or_boolean_prototype(x: Value) -> *mut Obj {
    intrinsic_obj(if x.is_symbol() {
        Intrinsic::SymbolPrototype
    } else if x.is_bigint() {
        Intrinsic::BigIntPrototype
    } else if x == Value::TRUE || x == Value::FALSE {
        Intrinsic::BooleanPrototype
    } else {
        Intrinsic::NumberPrototype
    })
}

/// The shape of a new error of `kind`, with or without its own `message`.
pub(crate) fn error_shape(kind: Kind, message: bool) -> *mut Shape {
    let (fresh, with) = unsafe { (*(&raw const STATE)).error_shapes[kind as usize] };
    assert!(!fresh.is_null(), "the realm has no prototype for errors of kind {kind:?}");
    if message { with } else { fresh }
}

/// `Function.prototype`, null when the realm has none.
pub(crate) fn function_prototype_obj() -> *mut Obj {
    intrinsic_obj(Intrinsic::FunctionPrototype)
}

/// Whether `o` is one of the prototypes made from the realm (which no object counts: shape.rs).
pub(crate) fn is_prototype(o: *mut Obj) -> bool {
    unsafe { (*(&raw const STATE)).owned.iter().any(|p| p.ptr::<Obj>() == o) }
}

/// The intrinsic's prototype (borrowed), if the realm made it.
pub(crate) fn intrinsic_prototype(i: Intrinsic) -> Option<Value> {
    let p = intrinsic(i);
    p.is_object().then_some(p)
}

/// The empty shape, no inline slots, of an object whose prototype is the intrinsic `i`, if the
/// realm made it (`Cx::new_object_with`: a map's iterator, a set's): `rt::root_shape`'s, found
/// once per context, where that is a lookup in a hash table at every object made.
pub(crate) fn intrinsic_root(i: Intrinsic) -> Option<*mut Shape> {
    unsafe {
        let slot = &raw mut (*(&raw mut STATE)).intrinsic_roots[index(i)];
        if (*slot).is_null() {
            let p = intrinsic_prototype(i)?;
            *slot = root_shape(p.ptr(), 0);
        }
        Some(*slot)
    }
}

/// The prototype made for `class` (borrowed), if the realm registered it.
pub(crate) fn class_prototype(class: &Class) -> Option<Value> {
    class_entry(class).map(|(p, _)| p)
}

/// The constructor made for `class` (borrowed): the value of its global binding, once the
/// globals are made (with the first module, or when the host asks for the global object).
pub(crate) fn class_constructor(class: &Class) -> Option<Value> {
    unsafe {
        let st = &raw const STATE;
        let i = (*st).realm?.globals.iter().position(|g| g.class().is_some_and(|c| core::ptr::eq(c, class)))?;
        let globals = &(*st).globals;
        globals.get(i).copied()
    }
}

/// The prototype made for `class` (borrowed), if the realm registered it, and whether its table
/// has a `@@toPrimitive` (`Date.prototype`): an instance of the class is then an object that
/// ToPrimitive must ask for one (`Runtime::hooks`).
pub(crate) fn class_entry(class: &Class) -> Option<(Value, bool)> {
    unsafe { (*(&raw const STATE)).classes.iter().find(|(c, ..)| core::ptr::eq(*c, class)).map(|(_, p, converts)| (*p, *converts)) }
}

/// A new plain object with no properties whose prototype is `proto` (a realm prototype, which
/// outlives it: see the module comment), sized for a constructor's properties.
pub(crate) fn new_instance(proto: Value) -> Value {
    unsafe {
        let o = rt::alloc(OBJECT_HEAD + 8 * INSTANCE_SLOTS as usize) as *mut Object;
        let shape = root_shape(proto.ptr(), INSTANCE_SLOTS);
        o.write(Object { obj: Obj { hdr: Header { rc: 1, kind: KIND_OBJECT, a: 0, b: 0, c: 0 }, shape }, extra: core::ptr::null_mut() });
        Value::object(o as *const Header)
    }
}

/// The shape of an iterator result `{ value, done }` (two inline slots, `Object.prototype` its
/// prototype), made once with the realm: `Cx::iter_result` makes one per step of an iterator.
pub(crate) fn iter_result_shape() -> *mut Shape {
    unsafe { (*(&raw const STATE)).iter_result }
}

/// The realm the running VM was made with.
pub(crate) fn realm() -> &'static Realm {
    unsafe { (*(&raw const STATE)).realm.expect("no VM exists") }
}

/// The realm of the VM that exists, if one does (the verifier's check of a module's globals).
pub(crate) fn current() -> Option<&'static Realm> {
    unsafe { (*(&raw const STATE)).realm }
}

/// Whether a module's first slots are `realm`'s globals, by name and untyped: what loading it
/// takes (the slots are filled in the realm's order with whatever the realm or the host put
/// there, which no typed read may assume), and what the verifier proves when a VM exists. The
/// compiler never makes another module and the bytecode reader refuses one; a module made by
/// hand (or the fuzzer's) is refused here with the reason.
pub(crate) fn check_globals(realm: &Realm, slots: &[String], types: &[crate::vm::SlotTy]) -> Result<(), String> {
    let names = realm.global_names();
    if slots.len() < names.len() || !slots.iter().zip(&names).all(|(s, n)| s == n) {
        return Err("the module was compiled for other globals than this VM's realm".into());
    }
    match types[..names.len()].iter().position(|t| *t != crate::vm::SlotTy::Dyn) {
        Some(s) => Err(format!("slot {s} is the global `{}`, which cannot be typed", names[s])),
        None => Ok(()),
    }
}

/// The values of the global bindings, in the order of `Realm::globals` (the slots the compiler
/// resolved their names to). Owned. Made once: every module and the global object (which a host
/// can ask for before any module) see the same functions.
pub(crate) fn globals() -> Vec<Value> {
    unsafe {
        let st = &raw mut STATE;
        if (*st).globals.is_empty() {
            // The statics the constructors get are the realm's (`Runtime::hooks`), as in `init`.
            let hooks = (*rt::rt()).hooks;
            (*st).globals = make_globals();
            // `Math` as made: what `MathF` knows it by.
            if let Some(i) = realm().globals.iter().position(|g| matches!(g, Global::Object("Math", _))) {
                (*st).math = crate::interp::math::Table::of((&(*st).globals)[i], i, realm().math);
            }
            // `String.prototype.charCodeAt` as made: what `StrCodeAt` knows it by.
            (*st).strcode.release();
            (*st).strcode = crate::interp::strcode::Table::of(string_prototype());
            (*rt::rt()).hooks = hooks;
        }
        let values = (*st).globals.clone();
        for v in &values {
            crate::object::incref_if_heap(*v);
        }
        values
    }
}

fn make_globals() -> Vec<Value> {
    let op = unsafe { (*rt::rt()).object_proto };
    // The constructors made so far, by the intrinsic their prototype is: a class whose prototype
    // `extends` one of them inherits from its constructor, as `class C extends P` does
    // (`TypeError`'s prototype is `Error`).
    let mut parents: Vec<(Intrinsic, Value)> = Vec::new();
    let mut values: Vec<Value> = realm()
        .globals
        .iter()
        .map(|g| match g {
            Global::This(_) => Value::UNDEFINED,
            Global::Function(name, f, arity) => new_native(name, *f, *arity),
            Global::Object(_, t) => table_object(t, op),
            Global::Class(c) | Global::Hidden(_, c) => {
                let proto = class_prototype(c).expect("a class the realm made");
                let f = new_constructor(c.name, c.constructor, c.length, proto);
                unsafe {
                    if let Some(parent) = c.extends.and_then(|i| parents.iter().find(|(p, _)| *p == i)).map(|(_, f)| *f) {
                        // A count on the parent, as a class constructor's shape holds (`counted`).
                        crate::object::incref(parent);
                        (*f.ptr::<Obj>()).shape = rt::function_root(parent.ptr(), true);
                    }
                    // The roots' constructors are no class's parent: a prototype that inherits
                    // from `Object.prototype` is no subclass's.
                    if let Some(i) = c.intrinsic.filter(|i| !matches!(i, Intrinsic::ObjectPrototype | Intrinsic::FunctionPrototype)) {
                        parents.push((i, f));
                    }
                    define_hidden_values(f, c.statics);
                    let p = proto.ptr::<Obj>();
                    if (*(*p).shape).find(ATOM_CONSTRUCTOR).is_none() {
                        define(p, ATOM_CONSTRUCTOR, f, Def::Data, HIDDEN);
                    }
                }
                f
            }
            Global::Number(_, x) => Value::literal(*x),
        })
        .collect();
    // The global object: made from the globals.
    unsafe {
        let st = &raw mut STATE;
        for (i, g) in realm().globals.iter().enumerate() {
            if !matches!(g, Global::This(_)) {
                continue;
            }
            if (*st).global_this == Value::UNDEFINED {
                let o = crate::func::plain_object(INSTANCE_SLOTS);
                for (g, v) in realm().globals.iter().zip(&values) {
                    if !matches!(g, Global::This(_) | Global::Hidden(..)) {
                        define(o.ptr(), intern(g.name()), *v, Def::Data, HIDDEN);
                    }
                }
                (*st).global_this = o;
            }
            crate::object::incref((*st).global_this);
            values[i] = (*st).global_this;
        }
    }
    values
}

/// A table's entries as (name, value, setter): its functions, numbers, strings, symbols,
/// aliases, getters and accessors (owned values; an accessor's value is its getter, and its
/// setter the third, undefined for every other entry), in the order of `table_names`.
fn table_values(t: &Table) -> Vec<(&'static str, Value, Value)> {
    let mut props: Vec<(&'static str, Value, Value)> = t
        .methods
        .iter()
        .map(|(name, f, arity)| (*name, new_native(&function_name(name), *f, *arity), Value::UNDEFINED))
        .collect();
    props.extend(t.numbers.iter().map(|(name, x)| (*name, Value::literal(*x), Value::UNDEFINED)));
    props.extend(t.strings.iter().map(|(name, s)| (*name, string::from_str(s), Value::UNDEFINED)));
    props.extend(t.symbols.iter().map(|(name, s)| (*name, Value::symbol(s.key()), Value::UNDEFINED)));
    for (name, of) in t.aliases {
        let i = t.methods.iter().position(|(m, ..)| m == of).unwrap_or_else(|| panic!("the alias {name} names no method {of}"));
        let f = props[i].1;
        unsafe { crate::object::incref(f) };
        props.push((*name, f, Value::UNDEFINED));
    }
    props.extend(t.getters.iter().map(|(name, f)| (*name, new_native(&format!("get {}", function_name(name)), *f, 0), Value::UNDEFINED)));
    props.extend(t.accessors.iter().map(|(name, get, set)| {
        let name_text = function_name(name);
        (*name, new_native(&format!("get {name_text}"), *get, 0), new_native(&format!("set {name_text}"), *set, 1))
    }));
    props
}

/// The names of a table's entries, in the order `table_values` gives them, each with its flags
/// (`table_flags`; `ACCESSOR`: a getter).
fn table_names(t: &Table) -> Vec<(&'static str, u8)> {
    let mut names: Vec<(&'static str, u8)> = t.methods.iter().map(|(name, ..)| (*name, table_flags(name, false))).collect();
    names.extend(t.numbers.iter().map(|(name, _)| (*name, CONSTANT)));
    names.extend(t.strings.iter().map(|(name, _)| (*name, table_flags(name, false))));
    // A symbol's property (`Symbol.iterator`) is a constant, as a number's.
    names.extend(t.symbols.iter().map(|(name, _)| (*name, CONSTANT)));
    names.extend(t.aliases.iter().map(|(name, _)| (*name, table_flags(name, false))));
    names.extend(t.getters.iter().map(|(name, _)| (*name, table_flags(name, true))));
    names.extend(t.accessors.iter().map(|(name, ..)| (*name, table_flags(name, true))));
    names
}

/// An object for a table, with `proto` as its prototype (null: none), every entry a hidden
/// property, undefined until `fill_table_object`; one inline slot to spare (a prototype's
/// `constructor`). Marked as a builtin's (`hdr.a`: `Handle::is_builtin`).
fn blank_table_object(t: &Table, proto: *mut Obj) -> Value {
    let names = table_names(t);
    unsafe {
        let cap = names.len() + 1;
        let mut shape = root_shape(proto, cap as u32);
        for (n, flags) in &names {
            shape = Shape::child_with(shape, table_key(n), *flags);
        }
        let o = rt::alloc_cell(OBJECT_HEAD + 8 * cap) as *mut Object;
        o.write(Object { obj: Obj { hdr: Header { rc: 1, kind: KIND_OBJECT, a: 1, b: 0, c: 0 }, shape }, extra: core::ptr::null_mut() });
        for i in 0..cap {
            *inline_slots(o).add(i) = Value::UNDEFINED;
        }
        Value::object(o as *const Header)
    }
}

/// `Function.prototype` called: it accepts any arguments and returns undefined.
fn function_prototype(_: &mut Cx, _: &Handle, _: Args) -> Result<Handle, Throw> {
    Ok(Handle::undefined())
}

/// Defines a table's entries on a function `f` as hidden properties (a class's statics,
/// `Function.prototype`'s methods).
unsafe fn define_hidden_values(f: Value, t: &Table) {
    for ((name, v, setter), (_, flags)) in table_values(t).into_iter().zip(table_names(t)) {
        unsafe {
            let def = if flags & ACCESSOR != 0 { Def::Getter } else { Def::Data };
            define(f.ptr(), table_key(name), v, def, flags & !ACCESSOR);
            decref_if_heap(v);
            if setter != Value::UNDEFINED {
                define(f.ptr(), table_key(name), setter, Def::Setter, flags & !ACCESSOR);
                decref_if_heap(setter);
            }
        }
    }
}

/// Puts a table's values into the object `blank_table_object` made for it: an accessor's slot
/// holds its pair.
fn fill_table_object(o: Value, t: &Table) {
    for (i, ((_, v, setter), (_, flags))) in table_values(t).into_iter().zip(table_names(t)).enumerate() {
        let v = if flags & ACCESSOR != 0 { new_accessor(v, setter) } else { v };
        unsafe { *inline_slots(o.ptr::<Object>()).add(i) = v };
    }
}

/// An object made from a table: `blank_table_object`, filled.
fn table_object(t: &Table, proto: *mut Obj) -> Value {
    let o = blank_table_object(t, proto);
    fill_table_object(o, t);
    o
}
