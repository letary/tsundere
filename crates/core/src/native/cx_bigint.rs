//! `Cx`: what the `BigInt` builtins ask of the VM: ToBigInt, NumberToBigInt, a BigInt's text in a
//! radix, `asIntN` / `asUintN`, ToNumeric; and what the 64-bit views ask (DataView's BigInt
//! accessors, the typed arrays' sort): a BigInt of a word and a BigInt's low word. The arithmetic
//! is `bigint.rs`'s; no other API does arithmetic on BigInts.

use super::{Cx, Handle, Throw};
use crate::bigint;
use crate::string::convert::{self, Numeric};
use crate::value::Value;

impl Cx {
    /// ToBigInt: a BigInt as it is, a boolean as 1n or 0n, a string through StringToBigInt (a
    /// SyntaxError for a text that is none); an object through ToPrimitive with the hint number
    /// first. Undefined, null, a number and a symbol are TypeErrors (V8's messages).
    pub fn to_bigint(&mut self, v: &Handle) -> Result<Handle, Throw> {
        if v.is_bigint() {
            return Ok(v.clone());
        }
        let js = self.js();
        Ok(Handle::from_raw(convert::to_bigint(js, v.raw())?))
    }

    /// The BigInt of a 64-bit word: its two's complement `i64` (`signed`) or its `u64` (what
    /// DataView's `getBigInt64` / `getBigUint64` read).
    pub fn bigint_of_word(&mut self, w: u64, signed: bool) -> Handle {
        Handle::from_raw(bigint::of_word(w, signed))
    }

    /// The low 64 bits of the BigInt `v`'s two's complement form: `BigInt.asUintN(64, v)`, the bits
    /// a `BigInt64Array` or a `BigUint64Array` stores (DataView's `setBigInt64`, the typed arrays'
    /// sort). Panics when `v` is no BigInt.
    pub fn bigint_word(&mut self, v: &Handle) -> u64 {
        assert!(v.is_bigint(), "bigint_word of a value that is no BigInt");
        unsafe { bigint::low_word(v.raw()) }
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
