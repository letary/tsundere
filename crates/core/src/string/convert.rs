//! The conversions of ECMAScript: ToString, ToNumber (StringToNumber is `parse`), ToPropertyKey
//! (as an atom), the canonical array index of a key, and `typeof`. The interpreter's slow paths,
//! `Cx` (so the builtins and `print`) and the property paths call these; none of them is written
//! anywhere else.
//!
//! An object converts through ToPrimitive (`primitive.rs`), which calls the program's `toString` /
//! `valueOf`: a conversion that can meet an object takes a `Js` (where to run JS, `js.rs`) and can
//! raise whatever the method raises. Its result is `Err(Stop)` then, with the exception pending.
//! The numeric fast paths never come here: they test for numbers inline and call a slow path for
//! anything else, which converts (`interp/coerce.rs`).
//!
//! A conversion that makes a string raises JS's RangeError when the string would be longer than
//! `MAX_LEN` ("Invalid string length"), and when nested values (an array inside an array, an error
//! whose message is an error) take it past the native stack budget (`rt::stack_exhausted`: "Maximum
//! call stack size exceeded").
//!
//! Two modes: ToString, the operation JS defines, and `display` / `describe`, the text of a value
//! in output and messages, which never runs JS and never fails: it gives an object's fixed text
//! (what JS gives while the program defines no `toString` / `valueOf` the object would find) and
//! stops where ToString would fail, keeping what it has.

pub use super::ConvError;
pub use super::parse::{is_space, string_to_number};
use super::primitive::{Hint, Prim, from_object, to_primitive};
use super::{StrBuf, Units, atom_of, find_atom, len, units, units_to_utf8_lossy};
use crate::error;
use crate::js::Js;
use crate::native::Throw;
use crate::object::{Array, Header, KIND_ARRAY, Obj, decref, decref_if_heap, incref, incref_if_heap, is_function_kind, lookup};
use crate::property::read_slot;
use crate::rt::{
    self, ATOM_BOOLEAN, ATOM_FUNCTION, ATOM_MESSAGE, ATOM_NAME, ATOM_NUMBER, ATOM_OBJECT, ATOM_STRING, ATOM_UNDEFINED,
};
use crate::value::Value;

/// ToString of any function. JS gives its source text, which the VM does not keep.
pub const FUNCTION_TEXT: &str = "function () { [native code] }";

/// A conversion stopped: in ToString mode the exception is pending in the VM; in display mode
/// nothing was raised (the text so far is kept).
pub(crate) struct Stop;

impl From<Stop> for Throw {
    fn from(_: Stop) -> Throw {
        Throw::pending()
    }
}

/// How a conversion to text runs: ToString as JS defines it, which runs JS (`Some`), or the text
/// of a value in a message or in output (`None`), which must not run JS, end the program or fail.
type Mode = Option<Js>;

/// The failure of a conversion that made too long or too deep a string: raised in ToString mode.
fn fail(mode: Mode, e: ConvError) -> Stop {
    if let Some(js) = mode {
        unsafe { (*js.vm).throw_conv(e) };
    }
    Stop
}

// ---------------------------------------------------------------------------------------------
// ToString

/// ToString of `v`, appended. An error leaves `b` holding part of the text.
pub(crate) fn push_value(js: Js, b: &mut StrBuf, v: Value) -> Result<(), Stop> {
    push(Some(js), b, v)
}

fn push(mode: Mode, b: &mut StrBuf, v: Value) -> Result<(), Stop> {
    unsafe {
        if v.is_string() {
            b.push_units(units(v.ptr()));
        } else if v.is_int() {
            push_int(b, v.as_int());
        } else if v.is_double() {
            b.push_latin1(ryu_js::Buffer::new().format(v.as_double()).as_bytes());
        } else if v.is_object() {
            match mode {
                // ToPrimitive with the hint string: the program's method, or the fixed text.
                Some(js) => match from_object(js, v, Hint::String)? {
                    Prim::Value(p) => {
                        let r = push(mode, b, p);
                        decref_if_heap(p);
                        r?
                    }
                    Prim::Default => push_default(mode, b, v)?,
                },
                None => push_default(mode, b, v)?,
            }
        } else if v.is_bigint() {
            push_bigint(b, v);
        } else if v.is_cell() {
            error::cell_leak();
        } else if v.is_symbol() {
            // ToString of a symbol is a TypeError; a message shows it as `Symbol(description)`.
            match mode {
                Some(js) => {
                    js.type_error("Cannot convert a Symbol value to a string");
                    return Err(Stop);
                }
                None => {
                    let text: Vec<u16> = rt::symbol_text(v.symbol_key()).encode_utf16().collect();
                    b.push_units(Units::Wide(&text));
                }
            }
        } else {
            b.push_latin1(match v {
                Value::UNDEFINED => b"undefined",
                Value::NULL => b"null",
                Value::TRUE => b"true",
                _ => b"false",
            });
        }
    }
    if b.is_over() { Err(fail(mode, ConvError::TooLong)) } else { Ok(()) }
}

#[inline(never)]
fn push_bigint(b: &mut StrBuf, v: Value) {
    unsafe { crate::bigint::with_text(v, 10, |t| b.push_latin1(t)) }
}

/// The fixed text of an object, what JS's default `toString` of its kind gives: an array's
/// elements joined with commas, a function's text, `Error.prototype.toString`, `[object Object]`.
fn push_default(mode: Mode, b: &mut StrBuf, v: Value) -> Result<(), Stop> {
    unsafe {
        match (*v.ptr::<Header>()).kind {
            KIND_ARRAY => push_array(mode, b, v.ptr()),
            k if is_function_kind(k) => {
                b.push_latin1(FUNCTION_TEXT.as_bytes());
                Ok(())
            }
            _ if is_error(v.ptr()) => push_error(mode, b, v.ptr()),
            _ => {
                b.push_latin1(b"[object Object]");
                Ok(())
            }
        }
    }
}

/// The fixed text of an object (`primitive::Prim::Default`) as a string (owned).
pub(crate) fn default_string(js: Js, v: Value) -> Result<Value, Stop> {
    let mut b = StrBuf::default();
    push_default(Some(js), &mut b, v)?;
    b.finish().map_err(|e| fail(Some(js), e))
}

fn push_int(b: &mut StrBuf, i: i32) {
    b.push_latin1(int_text(i, &mut [0; 11]));
}

/// The decimal text of an int32, written at the end of `digits`.
fn int_text(i: i32, digits: &mut [u8; 11]) -> &[u8] {
    let mut at = digits.len();
    let mut n = i.unsigned_abs();
    loop {
        at -= 1;
        digits[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    if i < 0 {
        at -= 1;
        digits[at] = b'-';
    }
    &digits[at..]
}

/// The objects being converted: one met again inside itself converts as empty. For an array that
/// is what V8 and SpiderMonkey do (the spec's join would recurse forever); for an error whose
/// `name` or `message` leads back to it JS overflows the stack (a skip-marked case).
static mut CONVERTING: Vec<*const Header> = Vec::new();

/// A mark on an object being converted (`CONVERTING`), removed when the guard drops. ToString of
/// an array takes one, and so does `Array.prototype.join` (through `Cx::cycle_guard`), so a join
/// that meets its own array again yields "" for it, as in V8.
pub struct CycleGuard(*const Header);

impl CycleGuard {
    /// `None` when `o` is already being converted further up; a guard otherwise (also for a
    /// primitive, which cannot be met again and is not marked).
    pub(crate) fn enter(o: Value) -> Option<CycleGuard> {
        if !o.is_object() {
            return Some(CycleGuard(core::ptr::null()));
        }
        let p = o.ptr::<Header>() as *const Header;
        unsafe {
            // Each access is its own borrow: conversions inside the guarded one re-enter here.
            if (*(&raw const CONVERTING)).contains(&p) {
                return None;
            }
            (*(&raw mut CONVERTING)).push(p);
        }
        Some(CycleGuard(p))
    }
}

impl Drop for CycleGuard {
    fn drop(&mut self) {
        if self.0.is_null() {
            return;
        }
        // Guards normally drop in reverse order; removing this one wherever it is keeps the marks
        // right even when they do not. One borrow per access, as everywhere a static is used.
        unsafe {
            let marks = &raw mut CONVERTING;
            if let Some(i) = (*marks).iter().rposition(|p| *p == self.0) {
                (*marks).remove(i);
            }
        }
    }
}

/// Runs `f` unless `o` is already being converted, and only while the native stack has room:
/// these are the conversions that recurse.
fn guarded(mode: Mode, o: *const Header, f: impl FnOnce() -> Result<(), Stop>) -> Result<(), Stop> {
    if crate::rt::stack_exhausted() {
        return Err(fail(mode, ConvError::TooDeep));
    }
    match CycleGuard::enter(Value::object(o)) {
        Some(_guard) => f(),
        None => Ok(()),
    }
}

/// `Array.prototype.join` with ",": `undefined` and `null` are empty. The length is read once, as
/// join reads it; an element's conversion can run JS that shrinks the array, and an index past
/// the new end reads as undefined. Each element is held while it converts.
unsafe fn push_array(mode: Mode, b: &mut StrBuf, a: *const Array) -> Result<(), Stop> {
    unsafe {
        guarded(mode, a as *const Header, || {
            let n = (*a).len as usize;
            for i in 0..n {
                if i > 0 {
                    b.push_latin1(b",");
                }
                if i >= (*a).len as usize {
                    continue;
                }
                let e = crate::object::array_get(a, i as u32);
                if e != Value::UNDEFINED && e != Value::NULL {
                    incref_if_heap(e);
                    let r = push(mode, b, e);
                    decref_if_heap(e);
                    r?;
                }
            }
            Ok(())
        })
    }
}

/// An error is `Error.prototype` or an object that inherits from it: its ToString is
/// `Error.prototype.toString`, the method JS would find on it or on its prototype chain. Any
/// context's (`error::is_error_object`).
unsafe fn is_error(o: *mut Obj) -> bool {
    unsafe { error::is_error_prototype(o) || error::inherits_error(o) }
}

/// `o[atom]` through the prototype chain, owned: a getter runs in ToString mode; in display mode an
/// accessor reads as undefined.
unsafe fn get(mode: Mode, o: *mut Obj, atom: u32) -> Result<Value, Stop> {
    unsafe {
        let Some((holder, slot)) = lookup(o, atom) else { return Ok(Value::UNDEFINED) };
        match mode {
            Some(js) => match read_slot(js, holder, slot, Value::object(o as *const Header)) {
                Value::EXCEPTION => Err(Stop),
                v => Ok(v),
            },
            None if (*(*holder).shape).is_accessor(slot) => Ok(Value::UNDEFINED),
            None => {
                let v = crate::object::slot_value(holder, slot);
                incref_if_heap(v);
                Ok(v)
            }
        }
    }
}

/// `Error.prototype.toString`: `name: message`; `name` alone when the message is empty, the
/// message alone when the name is. An undefined `name` is "Error", an undefined message "".
unsafe fn push_error(mode: Mode, b: &mut StrBuf, o: *mut Obj) -> Result<(), Stop> {
    unsafe {
        guarded(mode, o as *const Header, || {
            // Each part within the limit of the whole: a message gives up as soon as the whole would.
            let mut name = StrBuf::with_limit(b.limit());
            let mut msg = StrBuf::with_limit(b.limit());
            let parts = (|| {
                match get(mode, o, ATOM_NAME)? {
                    Value::UNDEFINED => name.push_latin1(b"Error"),
                    v => {
                        let r = push(mode, &mut name, v);
                        decref_if_heap(v);
                        r?
                    }
                }
                match get(mode, o, ATOM_MESSAGE)? {
                    Value::UNDEFINED => Ok(()),
                    v => {
                        let r = push(mode, &mut msg, v);
                        decref_if_heap(v);
                        r
                    }
                }
            })();
            b.push_units(name.units());
            if !name.is_empty() && !msg.is_empty() {
                b.push_latin1(b": ");
            }
            b.push_units(msg.units());
            parts
        })
    }
}

/// ToString as a string value (owned; a string is returned with one more count). A number's text
/// is made on the stack, not in a builder.
pub(crate) fn to_string(js: Js, v: Value) -> Result<Value, Stop> {
    if v.is_string() {
        unsafe { incref(v) };
        return Ok(v);
    }
    if v.is_int() {
        return Ok(super::from_latin1(int_text(v.as_int(), &mut [0; 11])));
    }
    if v.is_double() {
        return Ok(super::from_latin1(ryu_js::Buffer::new().format(v.as_double()).as_bytes()));
    }
    if v.is_bigint() {
        return Ok(bigint_string(v));
    }
    let mut b = StrBuf::default();
    push_value(js, &mut b, v)?;
    b.finish().map_err(|e| fail(Some(js), e))
}

/// The text ToString gives the number `v`, lent to `f` from the stack: ASCII, at most 25 bytes
/// (17 digits with a sign and the most a decimal point and zeros add, `-0.0000012345678901234567`;
/// an exponent's form is shorter). `None` when `v` is no number.
#[inline(always)]
pub(crate) fn with_number_text<R>(v: Value, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
    if v.is_int() {
        return Some(f(int_text(v.as_int(), &mut [0; 11])));
    }
    if v.is_double() {
        return Some(f(ryu_js::Buffer::new().format(v.as_double()).as_bytes()));
    }
    None
}

/// The decimal text of a BigInt (owned). Out of line: its buffer would cost `to_string` a register
/// on every call.
#[inline(never)]
fn bigint_string(v: Value) -> Value {
    unsafe { crate::bigint::with_text(v, 10, super::from_latin1) }
}

/// ToString as Rust text (a lone surrogate as U+FFFD): what `print` writes.
pub(crate) fn to_text(js: Js, v: Value) -> Result<String, Stop> {
    let mut b = StrBuf::default();
    push_value(js, &mut b, v)?;
    Ok(units_to_utf8_lossy(b.units()))
}

/// The text of a value for output that must not fail (the host's "Uncaught ..."): ToString's
/// text, or as much of it as ToString got to before it would have failed; an object's fixed text.
pub(crate) fn display(v: Value) -> String {
    display_upto(v, super::MAX_LEN)
}

/// `display`, stopping after about `limit` units: a message needs only the start of a value.
pub(crate) fn display_upto(v: Value, limit: usize) -> String {
    let mut b = StrBuf::with_limit(limit);
    let _ = push(None, &mut b, v);
    units_to_utf8_lossy(b.units())
}

/// The text of a number (no JS runs).
fn number_text(v: Value) -> StrBuf {
    let mut b = StrBuf::default();
    let _ = push(None, &mut b, v);
    b
}

// ---------------------------------------------------------------------------------------------
// ToNumber

/// ToNumber of a primitive; an object goes through ToPrimitive with the hint number.
pub(crate) fn to_number(js: Js, v: Value) -> Result<f64, Stop> {
    if v.is_object() {
        let p = unsafe { to_primitive(js, v, Hint::Number)? };
        let n = primitive_number(js.vm, p);
        unsafe { decref_if_heap(p) };
        return n;
    }
    primitive_number(js.vm, v)
}

/// ToNumber of a value that is not an object: no JS runs. A symbol and a BigInt have no number (a
/// TypeError; `Number(x)` converts a BigInt itself).
pub(crate) fn primitive_number(vm: *mut crate::vm::Vm, v: Value) -> Result<f64, Stop> {
    if v.is_symbol() {
        unsafe { (*vm).throw_type_error("Cannot convert a Symbol value to a number") };
        return Err(Stop);
    }
    if v.is_bigint() {
        unsafe { (*vm).throw_type_error(BIGINT_NUMBER) };
        return Err(Stop);
    }
    Ok(plain_number(v))
}

/// ToNumber's TypeError of a BigInt (V8's message).
pub(crate) const BIGINT_NUMBER: &str = "Cannot convert a BigInt value to a number";

/// ToNumber of a value that is neither an object, a symbol nor a BigInt: it cannot fail.
pub(crate) fn plain_number(v: Value) -> f64 {
    if let Some(f) = v.to_f64() {
        return f;
    }
    if v.is_string() {
        return string_to_number(unsafe { units(v.ptr()) });
    }
    match v {
        Value::UNDEFINED => f64::NAN,
        Value::NULL | Value::FALSE => 0.0,
        Value::TRUE => 1.0,
        _ if v.is_cell() => error::cell_leak(),
        _ => unreachable!("ToNumber of an object, a symbol or a BigInt"),
    }
}

/// What ToNumeric gives: a number, or a BigInt (owned: `release` gives its count back).
#[derive(Clone, Copy)]
pub(crate) enum Numeric {
    Num(f64),
    Big(Value),
}

impl Numeric {
    pub(crate) fn release(self) {
        if let Numeric::Big(b) = self {
            unsafe { decref(b) }
        }
    }
}

/// ToNumeric: a number or a BigInt as it is (a BigInt with one more count), anything else
/// ToNumber's; an object through ToPrimitive with the hint number, whose result may be a BigInt.
pub(crate) fn to_numeric(js: Js, v: Value) -> Result<Numeric, Stop> {
    if let Some(f) = v.to_f64() {
        return Ok(Numeric::Num(f));
    }
    if v.is_bigint() {
        unsafe { incref(v) };
        return Ok(Numeric::Big(v));
    }
    if v.is_object() {
        let p = unsafe { to_primitive(js, v, Hint::Number)? };
        if p.is_bigint() {
            return Ok(Numeric::Big(p));
        }
        let n = primitive_number(js.vm, p);
        unsafe { decref_if_heap(p) };
        return n.map(Numeric::Num);
    }
    primitive_number(js.vm, v).map(Numeric::Num)
}

/// StringToBigInt of a string value: the BigInt (owned), `None` when its text is none.
pub(crate) fn string_to_bigint(s: Value) -> Option<Value> {
    crate::bigint::parse(unsafe { units(s.ptr()) })
}

/// ToBigInt (owned): a BigInt as it is, a boolean as 1n or 0n, a string through StringToBigInt
/// (a SyntaxError for a text that is none); an object through ToPrimitive with the hint number.
/// Undefined, null, a number and a symbol are TypeErrors (V8's messages). What a store into a
/// typed array of BigInts converts with, and `Cx::to_bigint`.
pub(crate) fn to_bigint(js: Js, v: Value) -> Result<Value, Stop> {
    unsafe {
        if v.is_bigint() {
            incref(v);
            return Ok(v);
        }
        let p = if v.is_object() { to_primitive(js, v, Hint::Number)? } else { v };
        let r = primitive_bigint(js.vm, p);
        if v.is_object() {
            decref_if_heap(p);
        }
        r
    }
}

/// ToBigInt of a primitive (borrowed): no JS runs.
fn primitive_bigint(vm: *mut crate::vm::Vm, p: Value) -> Result<Value, Stop> {
    unsafe {
        if p.is_bigint() {
            incref(p);
            return Ok(p);
        }
        if p == Value::TRUE || p == Value::FALSE {
            return Ok(crate::bigint::of_i64((p == Value::TRUE) as i64));
        }
        if p.is_string() {
            if let Some(b) = string_to_bigint(p) {
                return Ok(b);
            }
            (*vm).throw_error(error::Kind::Syntax, &format!("Cannot convert {} to a BigInt", display(p)));
            return Err(Stop);
        }
        let text = if p.is_symbol() { rt::symbol_text(p.symbol_key()) } else { error::describe(p) };
        (*vm).throw_type_error(&format!("Cannot convert {text} to a BigInt"));
        Err(Stop)
    }
}

// ---------------------------------------------------------------------------------------------
// Property keys

/// ToPropertyKey, as the atom of the key's string or a symbol's key; an object key converts
/// through ToPrimitive with the hint string, whose result may be a symbol.
pub(crate) fn property_key(js: Js, v: Value) -> Result<u32, Stop> {
    unsafe {
        if v.is_string() {
            return Ok(atom_of(v.ptr()));
        }
        if v.is_int() {
            return Ok(rt::intern_wtf8(int_text(v.as_int(), &mut [0; 11])));
        }
        if v.is_symbol() {
            return Ok(v.symbol_key());
        }
        if v.is_object() {
            let p = to_primitive(js, v, Hint::String)?;
            let r = property_key(js, p);
            decref_if_heap(p);
            return r;
        }
        let s = to_string(js, v)?;
        let atom = atom_of(s.ptr());
        decref(s);
        Ok(atom)
    }
}

/// ToPropertyKey as a value: a symbol as it is, anything else its string (owned), nothing
/// interned: what a builtin converts a key argument with before it looks the key up.
pub(crate) fn key_value(js: Js, v: Value) -> Result<Value, Stop> {
    unsafe {
        if v.is_symbol() {
            return Ok(v);
        }
        if v.is_object() {
            let p = to_primitive(js, v, Hint::String)?;
            let r = key_value(js, p);
            decref_if_heap(p);
            return r;
        }
        to_string(js, v)
    }
}

/// The atom of a number as a property key (the key `{1: x}` or `o[1]` names): the atom of its
/// ToString, interned.
pub(crate) fn number_key(f: f64) -> u32 {
    match number_text(Value::literal(f)).units() {
        Units::Narrow(b) => rt::intern_wtf8(b),
        // The text of a number is ASCII.
        Units::Wide(_) => unreachable!(),
    }
}

/// ToPropertyKey for a read: the atom when the key's name was ever interned, `None` when it never
/// was, so that no object has the property (`rt::find_wtf8`). A read never interns.
pub(crate) fn existing_key(js: Js, v: Value) -> Result<Option<u32>, Stop> {
    unsafe {
        if v.is_string() {
            return Ok(find_atom(v.ptr()));
        }
        if v.is_int() {
            return Ok(rt::find_wtf8(int_text(v.as_int(), &mut [0; 11])));
        }
        if v.is_symbol() {
            return Ok(Some(v.symbol_key()));
        }
        if v.is_object() {
            let p = to_primitive(js, v, Hint::String)?;
            let r = existing_key(js, p);
            decref_if_heap(p);
            return r;
        }
        let s = to_string(js, v)?;
        let atom = find_atom(s.ptr());
        decref(s);
        Ok(atom)
    }
}

/// A key as an array index: an int32, a double that is one, or a string that is a canonical one
/// (`index_of_units`). The one definition the element paths use.
#[inline]
pub(crate) fn array_index(v: Value) -> Option<u32> {
    if v.is_int() {
        return (v.as_int() >= 0).then_some(v.as_int() as u32);
    }
    if v.is_string() {
        return index_of_units(unsafe { units(v.ptr()) });
    }
    match v.to_f64() {
        Some(f) => crate::number::array_index(f),
        None if v.is_bigint() => bigint_index(v),
        None => None,
    }
}

/// `array_index` of a BigInt: out of line, so that the function stays as small as it was.
#[inline(never)]
fn bigint_index(v: Value) -> Option<u32> {
    unsafe { crate::bigint::array_index(v) }
}

/// The array index a string names: a canonical decimal integer below 2^32 - 1 (`"0"`, `"12"`;
/// not `"01"`, `"-1"`, `"1.0"`).
pub fn index_of_units(u: Units) -> Option<u32> {
    let n = u.len();
    if n == 0 || n > 10 || (u.at(0) == b'0' as u16 && n > 1) {
        return None;
    }
    let mut x: u64 = 0;
    for i in 0..n {
        let c = u.at(i).wrapping_sub(b'0' as u16);
        if c > 9 {
            return None;
        }
        x = x * 10 + c as u64;
    }
    (x < u32::MAX as u64).then_some(x as u32)
}

/// The length of a string value.
pub(crate) fn length(s: Value) -> usize {
    unsafe { len(s.ptr()) }
}

// ---------------------------------------------------------------------------------------------
// typeof

/// The result of `typeof v` (owned).
pub(crate) fn type_of(v: Value) -> Value {
    let atom = if v.is_int() || v.is_double() {
        ATOM_NUMBER
    } else if v.is_string() {
        ATOM_STRING
    } else if v.is_object() {
        if unsafe { crate::object::is_callable(v.ptr()) } { ATOM_FUNCTION } else { ATOM_OBJECT }
    } else if v.is_cell() {
        error::cell_leak();
    } else if v.is_symbol() {
        rt::ATOM_SYMBOL
    } else if v.is_bigint() {
        // Interned when first asked for, not with the predefined names: those keep the atoms (and
        // so the hash tables' layouts) they had before BigInt.
        rt::intern("bigint")
    } else {
        match v {
            Value::UNDEFINED => ATOM_UNDEFINED,
            Value::NULL => ATOM_OBJECT,
            _ => ATOM_BOOLEAN,
        }
    };
    rt::atom_string(atom)
}

/// The values converted to strings in order (JS: each part's ToString before the next one's) and
/// concatenated: one new string (a template literal, `StrCat`). The converted parts are held on
/// the stack up to `SMALL` of them.
pub(crate) fn concat(js: Js, parts: &[Value]) -> Result<Value, Stop> {
    const SMALL: usize = 8;
    if parts.iter().all(|p| p.is_string()) {
        return unsafe { super::concat(parts).map_err(|e| fail(Some(js), e)) };
    }
    let mut small = [Value::UNDEFINED; SMALL];
    let mut large = Vec::new();
    let strs: &mut [Value] = if parts.len() <= SMALL {
        &mut small[..parts.len()]
    } else {
        large.resize(parts.len(), Value::UNDEFINED);
        &mut large
    };
    let mut done = 0;
    let mut r = Ok(());
    for &p in parts {
        match to_string(js, p) {
            Ok(s) => {
                strs[done] = s;
                done += 1;
            }
            Err(e) => {
                r = Err(e);
                break;
            }
        }
    }
    let out = r.and_then(|()| unsafe { super::concat(strs).map_err(|e| fail(Some(js), e)) });
    for &s in &strs[..done] {
        unsafe { decref(s) };
    }
    out
}
