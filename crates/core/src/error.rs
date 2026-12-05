//! Errors as values: the kinds of error the VM raises, building an error object, raising one
//! (`Vm::throw_*`), the texts of values in messages, and `instanceof`.
//!
//! An error is a plain object with an own `message` (a string) whose prototype is its kind's
//! prototype: that one has `name` (the kind's name) and `message` (""), and its own prototype is
//! `Error.prototype`. The prototypes are the realm's intrinsics (`realm.rs`, made from the
//! builtins crate's tables), and so are the constructors `Error`, `TypeError`, ... (classes of the
//! builtins crate). ToString of an error is `Error.prototype.toString`, which lives with every
//! other conversion in `string::convert`.
//!
//! Raising: a slow path makes a value the pending exception (`Vm::exception`, owned) and returns
//! `Value::EXCEPTION`; the opcode that called it unwinds (`interp/throw.rs`). A native function
//! raises through `Cx` and returns `Err(Throw)`, which the interpreter turns into `EXCEPTION`
//! (`native.rs`).
//!
//! What a program asks for that this engine cannot represent (an accessor as an array's element,
//! a sparse array of millions of holes) raises too: a TypeError, or a RangeError for a size past
//! the engine's limits, whose message says what is not supported (`unsupported`). The program goes
//! on only if it catches it: a visible difference, never a behaviour JS does not have. Nothing a
//! program does ends the process. The engine's own failures are no exception: an internal error
//! (a bug of the engine's, or a host that broke a rule of the embedding API) is a Rust panic, and
//! memory the system refuses for the engine's own bookkeeping is `vm::out_of_memory`.

use crate::js::Js;
use crate::object::{
    Bound, Header, KIND_BOUND, KIND_OBJECT, OBJECT_HEAD, Obj, Object, decref, decref_if_heap, inherits, inline_slots, is_function_kind,
};
use crate::realm::{self, INSTANCE_SLOTS};
use crate::rt;
use crate::string::{self, ConvError, convert};
use crate::value::Value;
use crate::vm::Vm;

/// The error kinds the VM and the builtins raise, which a realm provides a prototype for
/// (`Intrinsic::ErrorPrototype`). The first five are required (the VM raises them); `Eval` and
/// `URI` are optional (a builtin raises a URIError, nothing an EvalError): an error of a kind the
/// realm has no prototype for cannot be made (a panic, the embedder's bug).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Error,
    Type,
    Range,
    Reference,
    Syntax,
    Eval,
    URI,
}

pub(crate) const KINDS: usize = 7;

impl Kind {
    /// Every kind, in the order of their numbers.
    pub(crate) const ALL: [Kind; KINDS] = [Kind::Error, Kind::Type, Kind::Range, Kind::Reference, Kind::Syntax, Kind::Eval, Kind::URI];
}

/// The message of JS's RangeError for a string past the length limit (V8's text).
pub const INVALID_STRING_LENGTH: &str = "Invalid string length";

/// The message of JS's RangeError for a stack overflow (V8's text): the register stack, the
/// native stack budget of nested runs, a conversion nested too deep.
pub const STACK_OVERFLOW: &str = "Maximum call stack size exceeded";

/// Whether the object `o` is an error (JS's `[[ErrorData]]`): it inherits from `Error.prototype`
/// and is not one of the realm's prototypes (`TypeError.prototype` inherits from it too, and is
/// an ordinary object). That holds while only the error constructors and the VM make objects
/// under `Error.prototype`; a class that extends `Error` needs a mark set at construction.
///
/// Any context's: an error stays one in every context (`context.rs`, "Calls"), so the
/// `Error.prototype` of each carries a mark (`realm::ERROR_PROTOTYPE`), and a realm's prototype is
/// known by its own (`hdr.a` = 1, the table objects').
pub(crate) unsafe fn is_error_object(o: *mut Obj) -> bool {
    unsafe { inherits_error(o) && !((*o).hdr.kind == KIND_OBJECT && (*o).hdr.a == 1) }
}

/// Whether `p` is the `Error.prototype` of a context (its mark).
pub(crate) unsafe fn is_error_prototype(p: *mut Obj) -> bool {
    unsafe { (*p).hdr.kind == KIND_OBJECT && (*p).hdr.c == realm::ERROR_PROTOTYPE }
}

/// Whether the `Error.prototype` of a context is on the prototype chain of `o`.
pub(crate) unsafe fn inherits_error(o: *mut Obj) -> bool {
    unsafe {
        let mut q = (*(*o).shape).proto;
        while !q.is_null() {
            if is_error_prototype(q) {
                return true;
            }
            q = (*(*q).shape).proto;
        }
        false
    }
}

/// A new error of `kind`. `message`, a string, is owned and becomes its own `message`, not
/// enumerable (its shape's flag); without one the error has none of its own and reads its
/// prototype's "". The same size and shapes as an error a constructor makes (`Cx::new_instance`
/// and `Cx::define_hidden` of its `message`).
pub(crate) fn new_error(kind: Kind, message: Option<Value>) -> Value {
    unsafe {
        let shape = realm::error_shape(kind, message.is_some());
        let o = rt::alloc(OBJECT_HEAD + 8 * INSTANCE_SLOTS as usize) as *mut Object;
        o.write(Object { obj: Obj { hdr: Header { rc: 1, kind: KIND_OBJECT, a: 0, b: 0, c: 0 }, shape }, extra: core::ptr::null_mut() });
        *inline_slots(o) = message.unwrap_or(Value::UNDEFINED);
        Value::object(o as *const Header)
    }
}

impl Vm {
    /// Makes `v` (owned) the pending exception and returns `EXCEPTION`, for the caller to
    /// return in turn.
    pub(crate) fn throw(&mut self, v: Value) -> Value {
        // Nothing is pending here (the unwinder moves the value out); if something were, it is
        // replaced as JS would replace it, not leaked.
        self.trace_start(v);
        let old = core::mem::replace(&mut self.exception, v);
        if old.is_heap() {
            unsafe { decref(old) };
        }
        Value::EXCEPTION
    }

    /// Raises a new error of `kind` with this message.
    pub(crate) fn throw_error(&mut self, kind: Kind, msg: &str) -> Value {
        self.throw(new_error(kind, Some(string::from_str(msg))))
    }

    pub(crate) fn throw_type_error(&mut self, msg: &str) -> Value {
        self.throw_error(Kind::Type, msg)
    }

    pub(crate) fn throw_range_error(&mut self, msg: &str) -> Value {
        self.throw_error(Kind::Range, msg)
    }

    /// Raises the TypeError of something a program asked for that this engine does not support
    /// (`unsupported`).
    #[cold]
    #[inline(never)]
    pub(crate) fn throw_unsupported(&mut self, what: &str) -> Value {
        self.throw_type_error(&unsupported(what))
    }

    /// Raises the RangeError of a failed conversion or concatenation.
    #[cold]
    #[inline(never)]
    pub(crate) fn throw_conv(&mut self, e: ConvError) -> Value {
        self.throw_range_error(match e {
            ConvError::TooLong => INVALID_STRING_LENGTH,
            ConvError::TooDeep => STACK_OVERFLOW,
        })
    }

    /// The pending exception, which the caller now owns (the host, after `EXCEPTION`).
    pub(crate) fn take_exception(&mut self) -> Value {
        let e = core::mem::replace(&mut self.exception, Value::UNDEFINED);
        if self.tracing {
            self.trace_end(e);
        }
        e
    }
}

/// The message of the error a program gets when it asks for `what`, which this engine does not
/// support: `<what> is not supported by this engine`. A TypeError's where JS would have done it
/// (`Vm::throw_unsupported`), a RangeError's where it is a size past the engine's limits.
#[cold]
pub fn unsupported(what: &str) -> String {
    format!("{what} is not supported by this engine")
}

/// A closure cell met where a JS value is expected: a register that still holds one was read by
/// an instruction other than the cell opcodes, which is a compiler bug (the verifier proves that
/// no bytecode it accepts does it). An internal error here keeps the cell from being read as an
/// object (its `value` field would be taken for a shape pointer).
#[cold]
#[inline(never)]
pub(crate) fn cell_leak() -> ! {
    crate::vm::internal_error("internal error: a closure cell was used as a value")
}

/// A value in a message, the way V8 quotes it after a noun ("on string 'abc'"): its text, cut
/// short when long, so that no message comes near the string length limit. Only the start is
/// converted, and a value nested too deep stops early: building a message never fails.
pub(crate) fn describe(v: Value) -> String {
    cut(convert::display_upto(v, 4 * CUT))
}

/// A property name in a message, cut short like a value.
pub(crate) fn describe_name(atom: u32) -> String {
    cut(rt::atom_name(atom))
}

/// The characters of a value or a name a message keeps.
const CUT: usize = 100;

fn cut(s: String) -> String {
    match s.char_indices().nth(CUT) {
        Some((at, _)) => format!("{}...", &s[..at]),
        None => s,
    }
}

/// A value as V8 names it in "... is not a function" and "... is not iterable" without calling
/// into JS: its type, and a primitive's text ("number 5", "string \"abc\"", "object null",
/// "undefined", "object", "function", "symbol").
pub(crate) fn describe_typed(v: Value) -> String {
    if v == Value::UNDEFINED {
        return "undefined".to_string();
    }
    if v == Value::NULL {
        return "object null".to_string();
    }
    if v.is_object() {
        let f = is_function_kind(unsafe { (*v.ptr::<Header>()).kind });
        return if f { "function" } else { "object" }.to_string();
    }
    if v.is_symbol() {
        return "symbol".to_string();
    }
    if v.is_bigint() {
        return format!("bigint {}", cut(convert::display(v)));
    }
    if v.is_string() {
        let text = convert::display(v);
        let cut: String = text.chars().take(CUT).collect();
        return format!("string \"{cut}{}\"", if cut.len() < text.len() { "<...>" } else { "" });
    }
    let kind = if v == Value::TRUE || v == Value::FALSE { "boolean" } else { "number" };
    format!("{kind} {}", convert::display(v))
}

// ---------------------------------------------------------------------------------------------
// instanceof

/// `x instanceof f` (InstanceofOperator): `f[Symbol.hasInstance](x)` when `f` has such a method
/// that is not the realm's `Function.prototype[Symbol.hasInstance]`, else OrdinaryHasInstance
/// (what the realm's does, here without a call). The method is looked for only once a program
/// has given some object one (`Runtime::hooks`): until then every `f` would find the realm's.
/// `at` gives where the method runs (`Js::frame` reads the frame), asked only when it does.
#[inline(never)]
pub(crate) unsafe fn instance_of(vm: *mut Vm, at: impl Fn() -> Js + Copy, x: Value, f: Value) -> Value {
    unsafe {
        if !f.is_object() {
            return (*vm).throw_type_error("Right-hand side of 'instanceof' is not an object");
        }
        // A proxy's prototype chain is its target's (`proxy.rs`).
        let x = crate::proxy::target_of(x);
        if (rt::hooked(rt::HOOK_HAS_INSTANCE) || crate::proxy::is_proxy(f))
            && let Some(r) = has_instance_method(at(), x, f)
        {
            return r;
        }
        if !is_function_kind((*f.ptr::<Header>()).kind) {
            return (*vm).throw_type_error("Right-hand side of 'instanceof' is not callable");
        }
        has_instance(vm, at, f, x)
    }
}

/// `f[Symbol.hasInstance](x)` made a boolean, or `EXCEPTION`; `None` when `f` has no such method
/// or has the realm's.
#[cold]
#[inline(never)]
unsafe fn has_instance_method(js: Js, x: Value, f: Value) -> Option<Value> {
    unsafe {
        let m = crate::interp::get_atom(js, f, rt::SYM_HAS_INSTANCE);
        if m == Value::EXCEPTION {
            return Some(m);
        }
        if m == Value::UNDEFINED || m == Value::NULL || realm::builtin_has_instance(m) {
            decref_if_heap(m);
            return None;
        }
        if !crate::string::primitive::callable(m) {
            let msg = format!("{} is not a function", describe_typed(m));
            decref_if_heap(m);
            return Some(js.type_error(&msg));
        }
        let r = js.call(m, f, &[x]);
        decref(m);
        if r == Value::EXCEPTION {
            return Some(r);
        }
        let b = crate::interp::truthy(r);
        decref_if_heap(r);
        Some(Value::bool(b))
    }
}

/// OrdinaryHasInstance(f, x): false for an `f` that cannot be called, else `has_instance`. A
/// boolean, or `EXCEPTION`.
pub(crate) unsafe fn ordinary_has_instance(js: Js, f: Value, x: Value) -> Value {
    unsafe { if crate::string::primitive::callable(f) { has_instance(js.vm, move || js, f, x) } else { Value::FALSE } }
}

/// OrdinaryHasInstance of a function `f`: a bound function asks its target (`instanceof`
/// again); otherwise whether `f.prototype` is on `x`'s prototype chain. A constructor closure's
/// `prototype` is made on first need (`func::prototype_of`).
#[inline(always)]
unsafe fn has_instance(vm: *mut Vm, at: impl Fn() -> Js + Copy, f: Value, x: Value) -> Value {
    unsafe {
        if (*f.ptr::<Header>()).kind == KIND_BOUND {
            return instance_of(vm, at, x, (*f.ptr::<Bound>()).target);
        }
        if !x.is_object() {
            return Value::FALSE;
        }
        let proto = crate::func::prototype_of(f);
        if !proto.is_object() {
            let msg = format!("Function has non-object prototype '{}' in instanceof check", describe(proto));
            decref_if_heap(proto);
            return (*vm).throw_type_error(&msg);
        }
        let r = inherits(x.ptr(), proto.ptr());
        decref(proto);
        Value::bool(r)
    }
}
