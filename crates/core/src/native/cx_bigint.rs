//! `Cx`: what the `BigInt` builtins ask of the VM: ToBigInt, NumberToBigInt, a BigInt's text in a
//! radix, `asIntN` / `asUintN`, ToNumeric. The arithmetic is `bigint.rs`'s; no other API does
//! arithmetic on BigInts.

use super::{Cx, Handle, Hint, Throw};
use crate::bigint;
use crate::error::Kind;
use crate::string::convert::{self, Numeric};
use crate::value::Value;

impl Cx {
    /// ToBigInt: a BigInt as it is, a boolean as 1n or 0n, a string through StringToBigInt (a
    /// SyntaxError for a text that is none); an object through ToPrimitive with the hint number
    /// first. Undefined, null, a number and a symbol are TypeErrors (V8's messages).
    pub fn to_bigint(&mut self, v: &Handle) -> Result<Handle, Throw> {
        let p = if v.is_object() { self.to_primitive(v, Hint::Number)? } else { v.clone() };
        let x = p.raw();
        if x.is_bigint() {
            return Ok(p);
        }
        if x == Value::TRUE || x == Value::FALSE {
            return Ok(Handle::from_raw(bigint::of_i64((x == Value::TRUE) as i64)));
        }
        if x.is_string() {
            return match convert::string_to_bigint(x) {
                Some(b) => Ok(Handle::from_raw(b)),
                None => {
                    let text = self.to_rust_string(&p)?;
                    Err(self.error(Kind::Syntax, &format!("Cannot convert {text} to a BigInt")))
                }
            };
        }
        let text = if x.is_symbol() { self.symbol_string(&p).as_units().map(|u| crate::string::units_to_utf8_lossy(u)).unwrap_or_default() } else { p.describe() };
        Err(self.type_error(&format!("Cannot convert {text} to a BigInt")))
    }

    /// NumberToBigInt: the BigInt of an integral number; a RangeError for any other (V8's message).
    pub fn number_to_bigint(&mut self, f: f64) -> Result<Handle, Throw> {
        match bigint::of_f64(f) {
            Some(b) => Ok(Handle::from_raw(b)),
            None => {
                let text = Handle::number(f).describe();
                Err(self.range_error(&format!("The number {text} cannot be converted to a BigInt because it is not an integer")))
            }
        }
    }

    /// The text of the BigInt `v` in `radix` (2..=36), as a string. Panics when `v` is no BigInt
    /// or the radix is out of range (the caller's checks).
    pub fn bigint_to_string(&mut self, v: &Handle, radix: u32) -> Handle {
        assert!(v.is_bigint() && (2..=36).contains(&radix), "bigint_to_string of {:?} in radix {radix}", v.raw());
        Handle::from_raw(unsafe { bigint::with_text(v.raw(), radix, crate::string::from_latin1) })
    }

    /// `BigInt.asIntN(bits, v)` (`signed`) or `BigInt.asUintN(bits, v)` of the BigInt `v`: a
    /// RangeError when the result would pass the engine's size limit (`bigint::MAX_BITS`).
    /// Panics when `v` is no BigInt.
    pub fn bigint_as_n(&mut self, bits: u64, v: &Handle, signed: bool) -> Result<Handle, Throw> {
        assert!(v.is_bigint(), "bigint_as_n of a value that is no BigInt");
        match unsafe { bigint::as_n(self.vm(), bits, v.raw(), signed) } {
            Value::EXCEPTION => Err(Throw::pending()),
            r => Ok(Handle::from_raw(r)),
        }
    }

    /// ToNumeric: a number or a BigInt (an object through ToPrimitive with the hint number).
    pub fn to_numeric(&mut self, v: &Handle) -> Result<Handle, Throw> {
        if v.is_number() || v.is_bigint() {
            return Ok(v.clone());
        }
        let js = self.js();
        Ok(match convert::to_numeric(js, v.raw())? {
            Numeric::Num(f) => Handle::number(f),
            Numeric::Big(b) => Handle::from_raw(b),
        })
    }
}
