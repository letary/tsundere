//! The encodings between a string's UTF-16 code units and bytes: generalised UTF-8 (WTF-8, the
//! form of the atoms, which keeps lone surrogates) and lossy UTF-8 for output and messages.

use super::Units;

/// Generalised UTF-8: a surrogate pair is one code point, a lone surrogate is encoded as one.
pub fn units_to_wtf8(u: Units) -> Vec<u8> {
    let mut out = Vec::with_capacity(u.len());
    let mut i = 0;
    while i < u.len() {
        let c = u.at(i) as u32;
        let cp = if (0xd800..0xdc00).contains(&c) && i + 1 < u.len() && (0xdc00..0xe000).contains(&u.at(i + 1)) {
            i += 1;
            0x10000 + ((c - 0xd800) << 10) + (u.at(i) as u32 - 0xdc00)
        } else {
            c
        };
        if cp < 0x80 {
            out.push(cp as u8);
        } else if cp < 0x800 {
            out.extend([0xc0 | (cp >> 6) as u8, 0x80 | (cp & 0x3f) as u8]);
        } else if cp < 0x10000 {
            out.extend([0xe0 | (cp >> 12) as u8, 0x80 | (cp >> 6 & 0x3f) as u8, 0x80 | (cp & 0x3f) as u8]);
        } else {
            out.extend([
                0xf0 | (cp >> 18) as u8,
                0x80 | (cp >> 12 & 0x3f) as u8,
                0x80 | (cp >> 6 & 0x3f) as u8,
                0x80 | (cp & 0x3f) as u8,
            ]);
        }
        i += 1;
    }
    out
}

/// The UTF-16 units of well-formed generalised UTF-8.
pub fn wtf8_to_units(b: &[u8]) -> Vec<u16> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as u32;
        let tail = |k: usize| (b[i + k] & 0x3f) as u32;
        let (cp, n) = if c < 0x80 {
            (c, 1)
        } else if c < 0xe0 {
            ((c & 0x1f) << 6 | tail(1), 2)
        } else if c < 0xf0 {
            ((c & 0x0f) << 12 | tail(1) << 6 | tail(2), 3)
        } else {
            ((c & 0x07) << 18 | tail(1) << 12 | tail(2) << 6 | tail(3), 4)
        };
        if cp >= 0x10000 {
            out.extend([(0xd800 + ((cp - 0x10000) >> 10)) as u16, (0xdc00 + ((cp - 0x10000) & 0x3ff)) as u16]);
        } else {
            out.push(cp as u16);
        }
        i += n;
    }
    out
}

/// UTF-8 for output and messages: a lone surrogate becomes U+FFFD, as node writes it.
pub fn units_to_utf8_lossy(u: Units) -> String {
    match u {
        Units::Narrow(b) => b.iter().map(|c| *c as char).collect(),
        Units::Wide(w) => char::decode_utf16(w.iter().copied()).map(|r| r.unwrap_or('\u{fffd}')).collect(),
    }
}

pub fn wtf8_to_utf8_lossy(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => units_to_utf8_lossy(Units::Wide(&wtf8_to_units(b))),
    }
}
