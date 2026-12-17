//! Properties: what compiled code calls when a site's inline forms do not serve, and the
//! accessors it enters as calls.

use super::*;

// ---------------------------------------------------------------------------------------------
// Properties

/// `GetProp*` at `pc` on `x` (borrowed): the value (owned), `EXCEPTION`, or `LEAVE`. The site's own cached
/// forms, the shared cache, else the generic path (`get_prop_slow`, which caches as it goes and
/// runs a getter nested). A getter the site or the shared cache holds (`GetPropGetter`,
/// `poly::GET_GETTER`) is entered as a call is (`accessor`), with no lookup.
pub unsafe extern "C" fn get_prop(vm: *mut Vm, base: *mut Value, pc: *mut u32, x: u64) -> u64 {
    unsafe {
        let x = Value(x);
        if x.is_object() {
            let op = (*pc & 0xff) as u8;
            let o = x.ptr::<Obj>();
            let hit = (*o).shape == crate::interp::props::cached_shape(pc.add(2));
            let v = if hit && op == Op::GetPropOwn as u8 {
                Some(*inline_slots(o as *mut Object).add(c(*pc)))
            } else if hit && op == Op::GetPropExtra as u8 {
                Some(*(*(o as *mut Object)).extra.add(c(*pc)))
            } else if hit && op == Op::GetPropProto as u8 && *pc.add(crate::interp::props::EPOCH_GET) == (*rt::rt()).proto_epoch {
                Some(*crate::interp::props::cached_slot(pc))
            } else if hit
                && op == Op::GetPropGetter as u8
                && let Some(pair) = crate::interp::accessors::accessor_pair(pc, x)
            {
                let get = (*(*pair).ptr::<crate::object::Accessor>()).get;
                if crate::interp::accessors::enterable(get, 0) {
                    // A getter that only reads a property of `this` its read's cache answers:
                    // that slot, as the interpreter reads it (`accessors::plain_getter`).
                    match crate::interp::accessors::plain_getter(get, x) {
                        Some(v) => Some(v),
                        None => return accessor(vm, base, get, x, None),
                    }
                } else {
                    None
                }
            } else if op == Op::GetArrLen as u8 && (*o).hdr.kind == KIND_ARRAY {
                return Value::int((*(o as *mut Array)).len as i32).0;
            } else if op == Op::GetPropPoly as u8 {
                match crate::interp::poly::get_slot(pc, x) {
                    Some(Ok(v)) => return v.0,
                    Some(Err(get)) => return accessor(vm, base, get, x, None),
                    None => None,
                }
            } else {
                None
            };
            if let Some(v) = v {
                incref_if_heap(v);
                return v.0;
            }
        } else if (*pc & 0xff) as u8 == Op::GetPropProto as u8
            && let Some(v) = crate::interp::props::primitive_hit(pc, x)
        {
            // A string's or a number's method (`props::primitive_site`).
            return v.0;
        }
        // The generic path runs an inherited getter nested, where the interpreter enters it as a
        // frame: when the native stack is low, the interpreter does it.
        if native_stack_low() {
            return LEAVE;
        }
        crate::interp::props::get_prop_slow(vm, base, pc, x).0
    }
}

/// `get_prop` at a site that had not run when the function was compiled after it ran
/// (`plan::warm`: a path seldom taken), which compiled code reads by this call alone, no inline
/// form of a cache the site did not have. A site that has run by now holds a form of its cache:
/// each read there tells the JIT (`JIT_LEFT`, as an exit at a guess does), which compiles the
/// function again once as many came as compiling it is worth, with the site's form inline. A
/// path a function's first calls never took (the drag of bench/typed/events.ts, after its cards
/// made `emit` compiled again) is then not the VM's for good.
///
/// # Safety
///
/// As `get_prop`; `base` is the frame of compiled code (R[-3] its closure).
pub unsafe extern "C" fn get_prop_unrun(vm: *mut Vm, base: *mut Value, pc: *mut u32, x: u64) -> u64 {
    unsafe {
        let r = get_prop(vm, base, pc, x);
        if (*pc & 0xff) as u8 != Op::GetProp as u8
            && r != LEAVE
            && r != Value::EXCEPTION.0
            && let Some(left) = crate::vm::JIT_LEFT
        {
            let cl = (*base.sub(3)).ptr::<Closure>();
            left((*cl).proto as *mut Proto, pc.offset_from((*cl).code) as u32);
        }
        r
    }
}

/// `GetFieldD` at `pc` on `x` (borrowed) where its cached shape did not serve: the value (owned),
/// `EXCEPTION`, or `LEAVE` (the native stack is low: the generic path may run a getter nested), as
/// the handler's slow path computes it (`fields::decl_read`, which caches the shape it proves).
/// What compiled code calls for such a read outside a field group (`TSUN_DERE_GROUPS=0`).
pub unsafe extern "C" fn decl_get(vm: *mut Vm, base: *mut Value, pc: *mut u32, x: u64) -> u64 {
    unsafe {
        if native_stack_low() {
            return LEAVE;
        }
        crate::interp::fields::decl_read(vm, base, pc, Value(x)).0
    }
}

/// `SetFieldD` at `pc`: `x.name = v` (both borrowed) where its cached shape did not serve:
/// `UNDEFINED`, `EXCEPTION`, or `LEAVE`, as the handler's slow path does it (`fields::decl_write`).
pub unsafe extern "C" fn decl_set(vm: *mut Vm, base: *mut Value, pc: *mut u32, x: u64, v: u64) -> u64 {
    unsafe {
        if native_stack_low() {
            return LEAVE;
        }
        crate::interp::fields::decl_write(vm, base, pc, Value(x), Value(v)).0
    }
}

/// `GetGlobal A C` at `pc` of the frame at `base` (`base::op_getglobal`): the global's value
/// (owned), or `EXCEPTION` (the ReferenceError of a name not defined, or what a getter on the
/// global object raised), as the handler computes it. Compiled code calls it where a step would
/// build the interpreter's state around the handler and write R[A] for compiled code to read back.
pub unsafe extern "C" fn get_global(vm: *mut Vm, base: *mut Value, pc: *const u32) -> u64 {
    unsafe {
        let cl = (*base.sub(3)).ptr::<Closure>();
        crate::interp::base::get_global(vm, base, (*cl).k, *pc.add(1), c(*pc) != 0).0
    }
}

/// What `get_prop` and `set_prop` return when they did nothing because the native stack is low:
/// compiled code leaves to the interpreter at the instruction (see `call`). A pattern of the special
/// tag no value has.
pub const LEAVE: u64 = Value::EXCEPTION.bits() + 2;

/// `SetProp*` at `pc`: `x.name = v` (both borrowed): `UNDEFINED`, `EXCEPTION`, or `LEAVE`. The site's own
/// cached forms, the shared cache, else the generic path (a setter runs nested). A setter the site
/// or the shared cache holds (`SetPropSetter`, inherited or own, `poly::SET_SETTER`) is entered as a
/// call is (`accessor`), with no lookup.
pub unsafe extern "C" fn set_prop(vm: *mut Vm, base: *mut Value, pc: *mut u32, x: u64, v: u64) -> u64 {
    unsafe {
        let (x, v) = (Value(x), Value(v));
        if x.is_object() {
            let op = (*pc & 0xff) as u8;
            let o = x.ptr::<Object>();
            let shape = (*o).obj.shape;
            let cached = crate::interp::props::cached_shape(pc.add(2));
            if shape == cached && op == Op::SetPropOwn as u8 {
                incref_if_heap(v);
                set(inline_slots(o).add(c(*pc)), v);
                return Value::UNDEFINED.0;
            }
            if shape == cached && op == Op::SetPropExtra as u8 {
                incref_if_heap(v);
                set((*o).extra.add(c(*pc)), v);
                return Value::UNDEFINED.0;
            }
            if shape == cached && op == Op::SetPropNum as u8 {
                let kind = if *pc.add(crate::interp::props::EPOCH_SET) == 0 { Ty::F64 } else { Ty::I32 };
                if let Some(n) = crate::structs::value_of_kind(kind, v) {
                    *inline_slots(o).add(c(*pc)) = n;
                    return Value::UNDEFINED.0;
                }
            }
            if op == Op::SetPropAdd as u8
                && shape == (*cached).parent as *const rt::Shape
                && *pc.add(crate::interp::props::EPOCH_SET) == (*rt::rt()).proto_epoch
            {
                incref_if_heap(v);
                *inline_slots(o).add(c(*pc)) = v;
                (*o).obj.shape = cached;
                return Value::UNDEFINED.0;
            }
            if shape == cached
                && op == Op::SetPropSetter as u8
                && let Some(pair) = crate::interp::accessors::accessor_pair(pc, x)
            {
                let setter = (*(*pair).ptr::<crate::object::Accessor>()).set;
                if crate::interp::accessors::enterable(setter, 1) {
                    // A setter that only stores its argument into a property of `this` its store's
                    // cache answers: that store, as the interpreter makes it
                    // (`accessors::plain_setter`).
                    if crate::interp::accessors::plain_setter(setter, x, v) {
                        return Value::UNDEFINED.0;
                    }
                    return setter_result(accessor(vm, base, setter, x, Some(v)));
                }
            }
            if op == Op::SetPropPoly as u8 {
                match crate::interp::poly::set_slot(pc, x, v) {
                    Some(Ok(())) => return Value::UNDEFINED.0,
                    Some(Err(setter)) => return setter_result(accessor(vm, base, setter, x, Some(v))),
                    None => {}
                }
            }
        }
        if native_stack_low() {
            return LEAVE;
        }
        crate::interp::props::set_prop_slow(vm, base, pc, x, v).0
    }
}

/// `DefField` at `pc`: the field of `x` defined with `v` (both borrowed), `UNDEFINED`, `EXCEPTION`
/// or `LEAVE`: what compiled code does not write inline, as the handler does it
/// (`define::op_deffield`, whose slow path fills the cache). A typed layout's number given no
/// number converts it first (ToNumber, the program's `valueOf` run nested): when the native stack
/// is low, the interpreter does it.
pub unsafe extern "C" fn def_field(vm: *mut Vm, base: *mut Value, pc: *mut u32, x: u64, v: u64) -> u64 {
    unsafe {
        if native_stack_low() {
            return LEAVE;
        }
        crate::interp::define::def_field(vm, base, pc, Value(x), Value(v)).0
    }
}

/// An inherited getter or setter `f` (a closure `accessors::enterable` with its arguments) that a
/// property instruction of compiled code meets, entered as `call` enters a callee: on a frame
/// above the registers of the frame at `base` (as the interpreter's accessor frame is, but with
/// no slot for the instruction: it returns to `JIT_RET`), its compiled code called at once or the
/// interpreter run nested on it, with `this` and at most one argument (both borrowed). What it
/// returns (owned), `EXCEPTION` (pending; its frame is gone, as after a call), or `LEAVE` when the
/// native stack is low (nothing done: the interpreter enters it as a frame). The generic path it
/// stands for found the accessor by a lookup and called it through a native's nested call.
#[inline(never)]
pub(super) unsafe fn accessor(vm: *mut Vm, base: *mut Value, f: Value, this: Value, arg: Option<Value>) -> u64 {
    unsafe {
        if native_stack_low() {
            return LEAVE;
        }
        let fp = base.add((*(*base.sub(3)).ptr::<Closure>()).obj.hdr.b as usize);
        // The whole frame (the callee, the links, its registers, which cover `this` and the
        // argument), tested before anything is written above this frame's registers, as the
        // interpreter's accessor frame tests it: `enter` tests the same, but what is written by then
        // would be left with its counts.
        let nregs = (*f.ptr::<Closure>()).obj.hdr.b as usize;
        if fp as usize + (3 + nregs) * size_of::<Value>() > (*vm).stack_end as usize {
            crate::interp::calls::stack_overflow(vm);
            return Value::EXCEPTION.0;
        }
        crate::object::incref(f);
        set(fp, f);
        incref_if_heap(this);
        set(fp.add(3), this);
        let nargs = match arg {
            Some(v) => {
                incref_if_heap(v);
                set(fp.add(4), v);
                1
            }
            None => 0,
        };
        if enter(vm, base, fp, nargs) == CALL_THREW {
            return Value::EXCEPTION.0;
        }
        // The result is in the callee slot, which the callee's return left holding nothing else.
        let r = *fp;
        *fp = Value::UNDEFINED;
        r.0
    }
}

/// What `set_prop` answers for a setter `accessor` called: its result dropped.
#[inline(always)]
pub(super) unsafe fn setter_result(r: u64) -> u64 {
    unsafe {
        if r == Value::EXCEPTION.0 || r == LEAVE {
            return r;
        }
        crate::object::decref_if_heap(Value(r));
        Value::UNDEFINED.0
    }
}

// ---------------------------------------------------------------------------------------------
// Field groups: one proof for every typed field access of one value

/// A field of a group: its slot, its name, and what the group's accesses of it need of the slot
/// (`kind`: one of the `FIELD_*`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GroupField {
    pub slot: u32,
    pub atom: u32,
    pub kind: u32,
}

/// A typed field of kind `F64` (`GetFieldF`, `SetFieldF`, `GetFieldNF`).
pub const FIELD_F64: u32 = 0;
/// A typed field of kind `I32`.
pub const FIELD_I32: u32 = 1;
/// A declared field read as a value (`GetFieldD`): an own data property in an inline slot, of any
/// kind (`structs::data_slot`).
pub const FIELD_READ: u32 = 2;
/// A declared field written with any value (`SetFieldD`): that, writable and of no number kind
/// (`structs::store_slot`).
pub const FIELD_WRITE: u32 = 3;

/// The typed field accesses compiled code makes of one value with no code run between them (the
/// plan's `fields`): the shape proved last to hold every one of them (`shape`, which compiled code
/// compares the value's with: one test for the group, where each access had its own), and the
/// fields, each in the slot the code reads it at. Lives as long as the code. The shape is a class's
/// layout, freed with its prototype's tree when a context goes (`shape::free_dead_roots`): every
/// group forgets it then (`forget_groups`), since a new shape may take its address.
#[repr(C)]
pub struct FieldGroup {
    pub shape: *const rt::Shape,
    pub n: usize,
    pub fields: *const GroupField,
}

/// Every group made, which lives as long as the process (its code may).
static GROUPS: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

/// A group of `fields`, with nothing proved yet.
pub fn field_group(fields: &[GroupField]) -> *mut FieldGroup {
    let list: &'static [GroupField] = Box::leak(fields.to_vec().into_boxed_slice());
    let g = Box::leak(Box::new(FieldGroup { shape: core::ptr::null(), n: list.len(), fields: list.as_ptr() }));
    GROUPS.lock().unwrap_or_else(|e| e.into_inner()).push(g as *mut FieldGroup as usize);
    g
}

/// Every group's proof forgotten: shapes were freed (`Vm::forget_shapes`).
pub(crate) fn forget_groups() {
    for &g in GROUPS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        // SAFETY: a group `field_group` made, never freed.
        unsafe { (*(g as *mut FieldGroup)).shape = core::ptr::null() };
    }
}

/// Whether `x` is a plain object whose shape holds every field of `g`, each in its slot under its
/// name as the group's accesses need it (a typed field of its kind, `structs::is_field`; a declared
/// field's own data property, writable and of no number kind for a write, `structs::is_value_field`);
/// the shape is then the group's. Runs no code of the program.
///
/// # Safety
///
/// `g` is a group `field_group` made.
pub unsafe extern "C" fn prove_fields(g: *mut FieldGroup, x: u64) -> u32 {
    unsafe {
        let x = Value(x);
        if !x.is_object() {
            return 0;
        }
        let o = x.ptr::<Obj>();
        let shape = (*o).shape;
        if (*o).hdr.kind != crate::object::KIND_OBJECT {
            return 0;
        }
        for k in 0..(*g).n {
            let f = *(*g).fields.add(k);
            let ok = match f.kind {
                FIELD_F64 => crate::structs::is_field(shape, f.slot as usize, f.atom, Ty::F64),
                FIELD_I32 => crate::structs::is_field(shape, f.slot as usize, f.atom, Ty::I32),
                _ => crate::structs::is_value_field(shape, f.slot as usize, f.atom, f.kind == FIELD_WRITE),
            };
            if !ok {
                return 0;
            }
        }
        (*g).shape = shape;
        1
    }
}
