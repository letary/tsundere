//! `ArrayBuffer` (the constructor, `isView`, `byteLength`, `slice`) and `DataView`: a view of a
//! buffer's bytes read and written as numbers of any of the eight types, or as BigInts of 64 bits
//! (`getBigInt64` / `getBigUint64` and their setters), in either byte order. The buffers are the
//! VM's (`tsundere_core`'s `typedarray.rs`); a DataView is an object with native data (its buffer,
//! where it starts, how long it is), whose methods reach the bytes through `Cx::with_buffer`. Not
//! here: resizable buffers, `transfer`.

use crate::message_text;
use crate::typedarray::{byte_count, relative};
use tsundere_core::native::{Args, Class, Cx, Handle, Intrinsic, Table, Throw};
use tsundere_core::number::to_int32;

pub static ARRAY_BUFFER: Class = Class {
    name: "ArrayBuffer",
    constructor: array_buffer,
    length: 1,
    prototype: &Table {
        methods: &[("slice", slice, 2)],
        strings: &[("@@toStringTag", "ArrayBuffer")],
        getters: &[("byteLength", byte_length)],
        ..Table::EMPTY
    },
    statics: &Table { methods: &[("isView", is_view, 1)], getters: &[("@@species", crate::species)], ..Table::EMPTY },
    extends: None,
    intrinsic: Some(Intrinsic::ArrayBufferPrototype),
};

/// `new ArrayBuffer(length)`.
pub fn array_buffer(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !cx.is_construct() {
        return Err(cx.type_error("Constructor ArrayBuffer requires 'new'"));
    }
    let len = byte_count(cx, args.get(0), 1)?;
    let b = cx.array_buffer(&ARRAY_BUFFER, len)?;
    crate::for_new_target(cx, &ARRAY_BUFFER, b)
}

/// V8's TypeError for a method of `class` called on what is not one of its objects.
fn incompatible(cx: &mut Cx, method: &str, this: &Handle) -> Throw {
    match message_text(cx, this) {
        Ok(text) => cx.type_error(&format!("Method {method} called on incompatible receiver {text}")),
        Err(t) => t,
    }
}

/// `ArrayBuffer.isView(v)`: whether `v` is a typed array or a DataView.
pub fn is_view(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let v = args.get(0);
    let view = cx.typed_array_info(v).is_some() || cx.with_data::<View, _>(v, |_| ()).is_some();
    Ok(Handle::bool(view))
}

/// `get byteLength`: the buffer's length in bytes.
fn byte_length(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    match cx.array_buffer_len(this) {
        Some(n) => Ok(Handle::integer(n as i64)),
        None => Err(incompatible(cx, "get ArrayBuffer.prototype.byteLength", this)),
    }
}

/// `slice(start, end)`: a new ArrayBuffer with a copy of the bytes `start..end` (relative
/// indices), made by the species constructor (`this.constructor[Symbol.species]`), which must
/// give another ArrayBuffer at least that long.
pub fn slice(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let Some(len) = cx.array_buffer_len(this) else { return Err(incompatible(cx, "ArrayBuffer.prototype.slice", this)) };
    let from = relative(cx, args.get(0), len, 0)?;
    let to = relative(cx, args.get(1), len, len)?.max(from);
    let n = to - from;
    let made = match crate::species_constructor(cx, this)? {
        Some(c) if !cx.is_native(&c, array_buffer) => c,
        // The conversions may have run JS, but a buffer never shrinks.
        _ => {
            let bytes = cx.with_buffer(this, |b| b[from..to].to_vec()).expect("an ArrayBuffer");
            return Ok(cx.array_buffer_from(&ARRAY_BUFFER, &bytes));
        }
    };
    let new = cx.construct(&made, &[Handle::integer(n as i64)], &made)?;
    let Some(new_len) = cx.array_buffer_len(&new) else { return Err(cx.type_error("ArrayBuffer subclass returned this from species constructor")) };
    if new.strict_equals(this) {
        return Err(cx.type_error("ArrayBuffer subclass returned this from species constructor"));
    }
    if new_len < n {
        return Err(cx.type_error("Species constructor returned a too-small buffer"));
    }
    let bytes = cx.with_buffer(this, |b| b[from..to].to_vec()).expect("an ArrayBuffer");
    cx.with_buffer(&new, |b| b[..n].copy_from_slice(&bytes));
    Ok(new)
}

// ---------------------------------------------------------------------------------------------
// DataView

/// A DataView's native data: the buffer and the bytes of it the view covers.
struct View {
    buffer: Handle,
    offset: usize,
    len: usize,
}

impl tsundere_core::native::Trace for View {
    fn trace(&self, visit: &mut dyn FnMut(&Handle)) {
        visit(&self.buffer);
    }
}

/// The buffer of `v`, when it is a DataView, its offset and its length: what an inspector shows
/// (`inspect`).
pub(crate) fn view_of(cx: &mut Cx, v: &Handle) -> Option<(Handle, usize, usize)> {
    cx.with_data(v, |d: &mut View| (d.buffer.clone(), d.offset, d.len))
}

/// The types a DataView reads and writes: eight of numbers, two of BigInts.
#[derive(Clone, Copy, PartialEq)]
enum Num {
    Int8,
    Uint8,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Float32,
    Float64,
    BigInt64,
    BigUint64,
}

impl Num {
    fn size(self) -> usize {
        match self {
            Num::Int8 | Num::Uint8 => 1,
            Num::Int16 | Num::Uint16 => 2,
            Num::Int32 | Num::Uint32 | Num::Float32 => 4,
            Num::Float64 | Num::BigInt64 | Num::BigUint64 => 8,
        }
    }

    fn is_bigint(self) -> bool {
        matches!(self, Num::BigInt64 | Num::BigUint64)
    }

    /// The number the bytes (little-endian) stand for. The BigInts' types never come here
    /// (`get_value` makes their BigInt of the word), nor to `encode`.
    fn decode(self, b: [u8; 8]) -> f64 {
        let [b0, b1, b2, b3, ..] = b;
        match self {
            Num::Int8 => b0 as i8 as f64,
            Num::Uint8 => b0 as f64,
            Num::Int16 => i16::from_le_bytes([b0, b1]) as f64,
            Num::Uint16 => u16::from_le_bytes([b0, b1]) as f64,
            Num::Int32 => i32::from_le_bytes([b0, b1, b2, b3]) as f64,
            Num::Uint32 => u32::from_le_bytes([b0, b1, b2, b3]) as f64,
            Num::Float32 => f32::from_le_bytes([b0, b1, b2, b3]) as f64,
            Num::Float64 | Num::BigInt64 | Num::BigUint64 => f64::from_le_bytes(b),
        }
    }

    /// The bytes (little-endian) of `f` converted to this type: modulo 2^n for the integers, the
    /// nearest `f32` for Float32.
    fn encode(self, f: f64) -> [u8; 8] {
        let mut b = [0; 8];
        match self {
            Num::Int8 | Num::Uint8 => b[0] = to_int32(f) as u8,
            Num::Int16 | Num::Uint16 => b[..2].copy_from_slice(&(to_int32(f) as u16).to_le_bytes()),
            Num::Int32 | Num::Uint32 => b[..4].copy_from_slice(&(to_int32(f) as u32).to_le_bytes()),
            Num::Float32 => b[..4].copy_from_slice(&(f as f32).to_le_bytes()),
            Num::Float64 | Num::BigInt64 | Num::BigUint64 => b = f.to_le_bytes(),
        }
        b
    }
}

/// The getters and setters of `DataView.prototype`: each name with its function.
macro_rules! accessors {
    ($(($get:ident, $set:ident, $num:ident, $gname:literal, $sname:literal)),* $(,)?) => {
        $(
            fn $get(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
                get_value(cx, this, args, Num::$num, concat!("DataView.prototype.", $gname))
            }
            fn $set(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
                set_value(cx, this, args, Num::$num, concat!("DataView.prototype.", $sname))
            }
        )*
        const VIEW_METHODS: &[tsundere_core::native::Method] = &[$(($gname, $get, 1), ($sname, $set, 2)),*];
    };
}

accessors!(
    (get_int8, set_int8, Int8, "getInt8", "setInt8"),
    (get_uint8, set_uint8, Uint8, "getUint8", "setUint8"),
    (get_int16, set_int16, Int16, "getInt16", "setInt16"),
    (get_uint16, set_uint16, Uint16, "getUint16", "setUint16"),
    (get_int32, set_int32, Int32, "getInt32", "setInt32"),
    (get_uint32, set_uint32, Uint32, "getUint32", "setUint32"),
    (get_float32, set_float32, Float32, "getFloat32", "setFloat32"),
    (get_float64, set_float64, Float64, "getFloat64", "setFloat64"),
    (get_bigint64, set_bigint64, BigInt64, "getBigInt64", "setBigInt64"),
    (get_biguint64, set_biguint64, BigUint64, "getBigUint64", "setBigUint64"),
);

pub static DATA_VIEW: Class = Class {
    name: "DataView",
    constructor: data_view,
    length: 1,
    prototype: &Table {
        methods: VIEW_METHODS,
        strings: &[("@@toStringTag", "DataView")],
        getters: &[("buffer", view_buffer), ("byteLength", view_byte_length), ("byteOffset", view_byte_offset)],
        ..Table::EMPTY
    },
    statics: &Table::EMPTY,
    extends: None,
    intrinsic: None,
};

/// ToIndex(v) as a position or a length, with the RangeError to raise when it is not one.
fn to_index(cx: &mut Cx, v: &Handle, error: &dyn Fn(f64) -> String) -> Result<usize, Throw> {
    let n = cx.to_integer_or_infinity(v)?;
    if !(0.0..=(1u64 << 53) as f64).contains(&n) {
        return Err(cx.range_error(&error(n)));
    }
    Ok(n as usize)
}

/// `new DataView(buffer, byteOffset = 0, byteLength = what is left)`.
pub fn data_view(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !cx.is_construct() {
        return Err(cx.type_error("Constructor DataView requires 'new'"));
    }
    let buffer = args.get(0);
    let Some(size) = cx.array_buffer_len(buffer) else {
        return Err(cx.type_error("First argument to DataView constructor must be an ArrayBuffer"));
    };
    let outside = |n: f64| format!("Start offset {n} is outside the bounds of the buffer");
    let offset = to_index(cx, args.get(1), &outside)?;
    if offset > size {
        return Err(cx.range_error(&outside(offset as f64)));
    }
    let invalid = |n: f64| format!("Invalid DataView length {n}");
    let len = if args.get(2).is_undefined() { size - offset } else { to_index(cx, args.get(2), &invalid)? };
    if offset + len > size {
        return Err(cx.range_error(&invalid(len as f64)));
    }
    Ok(cx.new_instance_with(&DATA_VIEW, View { buffer: buffer.clone(), offset, len }))
}

/// The buffer, offset and length of the DataView `this`, or V8's TypeError naming `method`.
fn this_view(cx: &mut Cx, this: &Handle, method: &str) -> Result<(Handle, usize, usize), Throw> {
    match cx.with_data(this, |v: &mut View| (v.buffer.clone(), v.offset, v.len)) {
        Some(view) => Ok(view),
        None => Err(incompatible(cx, method, this)),
    }
}

/// GetViewValue: the number of type `num` at `byteOffset` of the view (big-endian unless
/// `littleEndian` is truthy).
fn get_value(cx: &mut Cx, this: &Handle, args: Args, num: Num, method: &str) -> Result<Handle, Throw> {
    let (buffer, offset, len) = this_view(cx, this, method)?;
    let at = to_index(cx, args.get(0), &|_| OUTSIDE.to_string())?;
    let little = args.get(1).to_boolean();
    let n = num.size();
    if at.saturating_add(n) > len {
        return Err(cx.range_error(OUTSIDE));
    }
    let mut b = [0; 8];
    cx.with_buffer(&buffer, |bytes| b[..n].copy_from_slice(&bytes[offset + at..offset + at + n])).expect("an ArrayBuffer");
    if !little {
        b[..n].reverse();
    }
    if num.is_bigint() {
        return Ok(cx.bigint_of_word(u64::from_le_bytes(b), num == Num::BigInt64));
    }
    Ok(Handle::number(num.decode(b)))
}

/// SetViewValue: ToNumber(value) (ToBigInt for the BigInts' types, its low 64 bits) stored as type
/// `num` at `byteOffset` of the view.
fn set_value(cx: &mut Cx, this: &Handle, args: Args, num: Num, method: &str) -> Result<Handle, Throw> {
    let (buffer, offset, len) = this_view(cx, this, method)?;
    let at = to_index(cx, args.get(0), &|_| OUTSIDE.to_string())?;
    let mut b = if num.is_bigint() {
        let v = cx.to_bigint(args.get(1))?;
        cx.bigint_word(&v).to_le_bytes()
    } else {
        let f = cx.to_number(args.get(1))?;
        num.encode(f)
    };
    let little = args.get(2).to_boolean();
    let n = num.size();
    if at.saturating_add(n) > len {
        return Err(cx.range_error(OUTSIDE));
    }
    if !little {
        b[..n].reverse();
    }
    cx.with_buffer(&buffer, |bytes| bytes[offset + at..offset + at + n].copy_from_slice(&b[..n])).expect("an ArrayBuffer");
    Ok(Handle::undefined())
}

/// V8's RangeError for an access outside the view.
const OUTSIDE: &str = "Offset is outside the bounds of the DataView";

/// `get buffer`.
fn view_buffer(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    Ok(this_view(cx, this, "get DataView.prototype.buffer")?.0)
}

/// `get byteLength`.
fn view_byte_length(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    Ok(Handle::integer(this_view(cx, this, "get DataView.prototype.byteLength")?.2 as i64))
}

/// `get byteOffset`.
fn view_byte_offset(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    Ok(Handle::integer(this_view(cx, this, "get DataView.prototype.byteOffset")?.1 as i64))
}
