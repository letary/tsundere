//! The URI functions: `encodeURI`, `encodeURIComponent`, `decodeURI`, `decodeURIComponent`.
//!
//! Encoding works on the string's UTF-16 units: a unit in the unescaped set stays as it is,
//! anything else is its code point's UTF-8 bytes as `%XX` (upper-case hex); a lone surrogate is a
//! URIError. Decoding turns each `%XX` sequence back: a byte below 0x80 is that character
//! (kept as its escape when it is in the reserved set `decodeURI` preserves), a lead byte and its
//! continuation bytes one code point, validated as UTF-8 is (no overlong form, no surrogate,
//! nothing past U+10FFFF), and anything malformed a URIError. V8's message for every failure is
//! "URI malformed".

use crate::string::units;
use tsundere_core::native::{Args, Cx, ErrorKind, Handle, StrBuf, Throw};

/// The characters `encodeURI` leaves and `decodeURI` keeps escaped: the URI reserved ones and `#`.
const RESERVED: &[u8] = b";/?:@&=+$,#";

/// The characters neither function escapes: ASCII letters and digits and `-_.!~*'()`.
fn always_unescaped(c: u16) -> bool {
    c < 0x80 && ((c as u8).is_ascii_alphanumeric() || b"-_.!~*'()".contains(&(c as u8)))
}

fn malformed(cx: &mut Cx) -> Throw {
    cx.error(ErrorKind::URI, "URI malformed")
}

/// Encode(ToString(uri), extra): `extra` is the reserved set for `encodeURI`, empty for
/// `encodeURIComponent`.
fn encode(cx: &mut Cx, uri: &Handle, extra: &[u8]) -> Result<Handle, Throw> {
    let s = cx.to_string(uri)?;
    let u = units(&s);
    let mut b = StrBuf::default();
    let mut k = 0;
    while k < u.len() {
        let c = u.at(k);
        if always_unescaped(c) || (c < 0x80 && extra.contains(&(c as u8))) {
            b.push_unit(c);
            k += 1;
            continue;
        }
        // The code point at `k`: a surrogate pair is one, a lone surrogate a URIError.
        let cp = match c {
            0xD800..=0xDBFF if k + 1 < u.len() && (0xDC00..=0xDFFF).contains(&u.at(k + 1)) => {
                let lo = u.at(k + 1);
                k += 2;
                0x10000 + ((c as u32 - 0xD800) << 10) + (lo as u32 - 0xDC00)
            }
            0xD800..=0xDFFF => return Err(malformed(cx)),
            _ => {
                k += 1;
                c as u32
            }
        };
        let ch = char::from_u32(cp).expect("a code point that is no surrogate");
        let mut bytes = [0u8; 4];
        for byte in ch.encode_utf8(&mut bytes).bytes() {
            b.push_str(&format!("%{byte:02X}"));
        }
    }
    cx.string_from(&b)
}

/// The value of the hex digit `c`.
fn hex(c: u16) -> Option<u8> {
    char::from_u32(c as u32)?.to_digit(16).map(|d| d as u8)
}

/// Decode(ToString(uri), preserve): `preserve` is the reserved set for `decodeURI`, empty for
/// `decodeURIComponent`.
fn decode(cx: &mut Cx, uri: &Handle, preserve: &[u8]) -> Result<Handle, Throw> {
    let s = cx.to_string(uri)?;
    let u = units(&s);
    let len = u.len();
    // The byte of the escape `%XX` at `k`, when there is a well-formed one.
    let octet = |k: usize| -> Option<u8> {
        if k + 3 > len || u.at(k) != b'%' as u16 {
            return None;
        }
        Some(hex(u.at(k + 1))? << 4 | hex(u.at(k + 2))?)
    };
    let mut b = StrBuf::default();
    let mut k = 0;
    while k < len {
        let c = u.at(k);
        if c != b'%' as u16 {
            b.push_unit(c);
            k += 1;
            continue;
        }
        let Some(lead) = octet(k) else { return Err(malformed(cx)) };
        let n = lead.leading_ones() as usize;
        if n == 0 {
            if preserve.contains(&lead) {
                // The escape as it was written (its hex digits in their case).
                for i in k..k + 3 {
                    b.push_unit(u.at(i));
                }
            } else {
                b.push_unit(lead as u16);
            }
            k += 3;
            continue;
        }
        if n == 1 || n > 4 {
            return Err(malformed(cx));
        }
        let mut bytes = [lead, 0, 0, 0];
        for (j, byte) in bytes.iter_mut().enumerate().take(n).skip(1) {
            match octet(k + 3 * j) {
                Some(cont) => *byte = cont,
                None => return Err(malformed(cx)),
            }
        }
        // `from_utf8` refuses what the spec does: a continuation byte that is none, an overlong
        // form, a surrogate, a code point past U+10FFFF.
        let Ok(text) = core::str::from_utf8(&bytes[..n]) else { return Err(malformed(cx)) };
        let mut pair = [0u16; 2];
        for unit in text.chars().next().expect("one code point").encode_utf16(&mut pair) {
            b.push_unit(*unit);
        }
        k += 3 * n;
    }
    cx.string_from(&b)
}

/// `encodeURI(uri)`.
pub fn encode_uri(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    encode(cx, args.get(0), RESERVED)
}

/// `encodeURIComponent(component)`.
pub fn encode_uri_component(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    encode(cx, args.get(0), b"")
}

/// `decodeURI(uri)`.
pub fn decode_uri(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    decode(cx, args.get(0), RESERVED)
}

/// `decodeURIComponent(component)`.
pub fn decode_uri_component(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    decode(cx, args.get(0), b"")
}
