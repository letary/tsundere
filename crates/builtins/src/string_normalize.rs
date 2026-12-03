//! `String.prototype.normalize`: the four Unicode normalization forms, by ICU4X's normalizer
//! (`icu_normalizer`, its data compiled in), which works on UTF-16 directly.
//!
//! JS keeps a lone surrogate as it is, where the normalizer would replace it with U+FFFD: the
//! string is normalized in the pieces between lone surrogates, which are copied through. That
//! is the same result, as a lone surrogate is a starter nothing composes with: no mark is
//! reordered or composed across it.

use crate::string::{this_string, units};
use icu_normalizer::{ComposingNormalizerBorrowed, DecomposingNormalizerBorrowed};
use tsundere_core::native::{Args, Cx, Handle, StrBuf, Throw, Units};

#[derive(Clone, Copy)]
enum Form {
    Nfc,
    Nfd,
    Nfkc,
    Nfkd,
}

/// Appends the normalization of `u` (no lone surrogate in it) to `out`.
fn normalize_into(form: Form, u: &[u16], out: &mut Vec<u16>) {
    let n = match form {
        Form::Nfc => ComposingNormalizerBorrowed::new_nfc().normalize_utf16(u),
        Form::Nfkc => ComposingNormalizerBorrowed::new_nfkc().normalize_utf16(u),
        Form::Nfd => DecomposingNormalizerBorrowed::new_nfd().normalize_utf16(u),
        Form::Nfkd => DecomposingNormalizerBorrowed::new_nfkd().normalize_utf16(u),
    };
    out.extend_from_slice(&n);
}

/// `normalize(form)`: the string in the form named "NFC" (the default), "NFD", "NFKC" or
/// "NFKD"; any other name is a RangeError.
pub fn normalize(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.normalize")?;
    let form = if args.get(0).is_undefined() {
        Form::Nfc
    } else {
        let f = cx.to_string(args.get(0))?;
        match cx.to_rust_string(&f)?.as_str() {
            "NFC" => Form::Nfc,
            "NFD" => Form::Nfd,
            "NFKC" => Form::Nfkc,
            "NFKD" => Form::Nfkd,
            _ => return Err(cx.range_error("The normalization form should be one of NFC, NFD, NFKC, NFKD.")),
        }
    };
    let wide: Vec<u16>;
    let u: &[u16] = match units(&s) {
        // Every Latin-1 character is in NFC already.
        Units::Narrow(_) if matches!(form, Form::Nfc) => return Ok(s),
        Units::Narrow(b) => {
            wide = b.iter().map(|&x| x as u16).collect();
            &wide
        }
        Units::Wide(w) => w,
    };
    let mut out = Vec::with_capacity(u.len());
    let (mut start, mut i) = (0, 0);
    while i < u.len() {
        let c = u[i];
        if (0xD800..0xDC00).contains(&c) && i + 1 < u.len() && (0xDC00..0xE000).contains(&u[i + 1]) {
            i += 2;
            continue;
        }
        if (0xD800..0xE000).contains(&c) {
            normalize_into(form, &u[start..i], &mut out);
            out.push(c);
            start = i + 1;
        }
        i += 1;
    }
    normalize_into(form, &u[start..], &mut out);
    if out.as_slice() == u {
        return Ok(s);
    }
    let mut b = StrBuf::default();
    b.push_units(Units::Wide(&out));
    cx.string_from(&b)
}
