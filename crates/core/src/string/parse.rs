//! StringToNumber: the numeric value of a string's text, which ToNumber of a string is.

use super::Units;

/// WhiteSpace and LineTerminator, which StringToNumber trims (and `trim`, `parseInt` and
/// `parseFloat`, through `native::is_space`).
pub fn is_space(c: u16) -> bool {
    matches!(c, 0x09..=0x0d | 0x20 | 0xa0 | 0x1680 | 0x2000..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff)
}

/// StringToNumber: the string trimmed is empty (0), a decimal literal with an optional sign and
/// exponent, `Infinity` with an optional sign, or an unsigned `0x` / `0o` / `0b` integer; anything
/// else is NaN.
pub fn string_to_number(u: Units) -> f64 {
    let (mut lo, mut hi) = (0, u.len());
    while lo < hi && is_space(u.at(lo)) {
        lo += 1;
    }
    while hi > lo && is_space(u.at(hi - 1)) {
        hi -= 1;
    }
    if lo == hi {
        return 0.0;
    }
    // A numeric literal is ASCII.
    let mut s = Vec::with_capacity(hi - lo);
    for i in lo..hi {
        let c = u.at(i);
        if c >= 0x80 {
            return f64::NAN;
        }
        s.push(c as u8);
    }
    parse_numeric(&s)
}

fn parse_numeric(s: &[u8]) -> f64 {
    if s.len() > 2 && s[0] == b'0' {
        let radix = match s[1] | 0x20 {
            b'x' => 16,
            b'o' => 8,
            b'b' => 2,
            _ => 0,
        };
        if radix != 0 {
            return parse_pow2_radix(&s[2..], radix);
        }
    }
    let body = if matches!(s[0], b'+' | b'-') { &s[1..] } else { s };
    if body == b"Infinity" {
        return if s[0] == b'-' { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    let digits = |from: usize| body[from.min(body.len())..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut i = digits(0);
    let mut mantissa = i;
    if i < body.len() && body[i] == b'.' {
        let f = digits(i + 1);
        mantissa += f;
        i += 1 + f;
    }
    if mantissa == 0 {
        return f64::NAN;
    }
    if i < body.len() && body[i] | 0x20 == b'e' {
        i += 1;
        if i < body.len() && matches!(body[i], b'+' | b'-') {
            i += 1;
        }
        let e = digits(i);
        if e == 0 {
            return f64::NAN;
        }
        i += e;
    }
    if i != body.len() {
        return f64::NAN;
    }
    // The grammar is checked: Rust's parser reads this language, correctly rounded.
    std::str::from_utf8(s).ok().and_then(|t| t.parse().ok()).unwrap_or(f64::NAN)
}

/// The digits of a `0x` / `0o` / `0b` literal, rounded to the nearest double like a decimal one.
fn parse_pow2_radix(digits: &[u8], radix: u32) -> f64 {
    let shift = radix.trailing_zeros();
    // The leading bits, at most 60 of them; the rest only count as a binary exponent and a
    // sticky bit, which makes the final conversion round correctly.
    let mut m: u64 = 0;
    let mut exp = 0;
    let mut sticky = false;
    for &c in digits {
        let Some(d) = (c as char).to_digit(radix) else { return f64::NAN };
        if m >> 56 == 0 {
            m = m << shift | d as u64;
        } else {
            exp += shift as i32;
            sticky |= d != 0;
        }
    }
    if sticky {
        m |= 1;
    }
    m as f64 * 2f64.powi(exp)
}
