//! The formatting of numbers that ToString does not cover: `toFixed`, `toExponential` and
//! `toPrecision` round the exact value of the double (the spec's "let n be an integer for which
//! n / 10^f - x is as close to zero as possible"), so they work on its exact decimal expansion,
//! made with a small big integer; `toString(radix)` is V8's algorithm, digit for digit, because
//! the spec leaves the digits of a fraction in another radix to the implementation and node is
//! the oracle.

/// A positive number in decimal: `0.d1 d2 d3 ... × 10^point`. `digits` are ASCII, the first is not
/// '0' and the last is not '0' either; no digits is zero.
pub struct Decimal {
    pub digits: Vec<u8>,
    pub point: i32,
}

impl Decimal {
    /// The exact value of a finite double above zero: every double is a finite decimal fraction
    /// (`m × 2^e` is `m × 5^-e / 10^-e`), at most 767 significant digits.
    pub fn exact(x: f64) -> Decimal {
        debug_assert!(x.is_finite() && x > 0.0);
        let bits = x.to_bits();
        let biased = ((bits >> 52) & 0x7ff) as i32;
        let fraction = bits & ((1 << 52) - 1);
        let (mut m, mut e) = if biased == 0 { (fraction, -1074) } else { (fraction | 1 << 52, biased - 1075) };
        // Trailing zero bits only cost work.
        let tz = m.trailing_zeros() as i32;
        m >>= tz;
        e += tz;
        let mut n = Big::from(m);
        let shift = if e >= 0 {
            n.shl(e as u32);
            0
        } else {
            n.mul_pow5((-e) as u32);
            e
        };
        let digits = n.into_decimal();
        let point = digits.len() as i32 + shift;
        Decimal::trimmed(digits, point)
    }

    /// The digits of a number's ToString text (`"123"`, `"0.001"`, `"1.5e-7"`, `"1e+21"`), for a
    /// positive finite number: the shortest digits that round-trip, which `toExponential()`
    /// without an argument prints.
    pub fn parse(text: &[u8]) -> Decimal {
        let (mantissa, exp) = match text.iter().position(|&c| c == b'e') {
            Some(i) => {
                let e = &text[i + 1..];
                let (neg, e) = match e.first() {
                    Some(b'-') => (true, &e[1..]),
                    Some(b'+') => (false, &e[1..]),
                    _ => (false, e),
                };
                let v = e.iter().fold(0i32, |a, c| a * 10 + (c - b'0') as i32);
                (&text[..i], if neg { -v } else { v })
            }
            None => (text, 0),
        };
        let int_len = mantissa.iter().position(|&c| c == b'.').unwrap_or(mantissa.len());
        let digits: Vec<u8> = mantissa.iter().copied().filter(|c| c.is_ascii_digit()).collect();
        Decimal::trimmed(digits, int_len as i32 + exp)
    }

    /// Without leading zeros (each moves the point) and trailing ones.
    fn trimmed(mut digits: Vec<u8>, mut point: i32) -> Decimal {
        let lead = digits.iter().take_while(|&&c| c == b'0').count();
        digits.drain(..lead);
        point -= lead as i32;
        while digits.last() == Some(&b'0') {
            digits.pop();
        }
        Decimal { digits, point }
    }

    /// Rounds to the first `keep` digits (which may be none, or fewer than zero: the value is then
    /// below a unit of the place kept). A tie rounds up: the larger of two candidates, which is
    /// what the spec picks for a positive value.
    pub fn round(&mut self, keep: i64) {
        if keep >= self.digits.len() as i64 {
            return;
        }
        if keep < 0 {
            self.digits.clear();
            return;
        }
        let keep = keep as usize;
        let up = self.digits[keep] >= b'5';
        self.digits.truncate(keep);
        if up {
            // Carry: trailing nines become zeros (dropped), the digit before them goes up.
            while self.digits.last() == Some(&b'9') {
                self.digits.pop();
            }
            match self.digits.last_mut() {
                Some(d) => *d += 1,
                None => {
                    self.digits.push(b'1');
                    self.point += 1;
                }
            }
        }
        while self.digits.last() == Some(&b'0') {
            self.digits.pop();
        }
    }

    /// The digits padded with zeros to `n` (at least as many as there are).
    fn padded(&self, n: usize) -> Vec<u8> {
        let mut d = self.digits.clone();
        d.resize(n.max(d.len()), b'0');
        d
    }
}

/// `toFixed(f)` of a value below 10^21 without its sign (the caller handles the sign and
/// ToString's range).
pub fn fixed(x: f64, f: usize) -> String {
    // n = round(x × 10^f) as decimal digits.
    let mut n = if x == 0.0 {
        b"0".to_vec()
    } else {
        let mut d = Decimal::exact(x);
        d.round(d.point as i64 + f as i64);
        if d.digits.is_empty() { b"0".to_vec() } else { d.padded((d.point + f as i32) as usize) }
    };
    if f != 0 {
        if n.len() <= f {
            let mut z = vec![b'0'; f + 1 - n.len()];
            z.extend_from_slice(&n);
            n = z;
        }
        n.insert(n.len() - f, b'.');
    }
    String::from_utf8(n).expect("ASCII")
}

/// `toExponential` of a value not below zero, without its sign: `f` digits after the point, or
/// (`None`) the shortest round-trip digits, `shortest` (ToString's; given for a nonzero value).
pub fn exponential(x: f64, f: Option<usize>, shortest: Option<Decimal>) -> String {
    let (m, e) = if x == 0.0 {
        (vec![b'0'; f.unwrap_or(0) + 1], 0)
    } else {
        let d = match f {
            Some(f) => {
                let mut d = Decimal::exact(x);
                d.round(f as i64 + 1);
                d
            }
            None => shortest.expect("the shortest digits of a nonzero value"),
        };
        (d.padded(f.map_or(d.digits.len(), |f| f + 1)), d.point - 1)
    };
    let mut s = String::with_capacity(m.len() + 6);
    s.push(m[0] as char);
    if m.len() > 1 {
        s.push('.');
        s.extend(m[1..].iter().map(|&c| c as char));
    }
    s.push('e');
    s.push(if e >= 0 { '+' } else { '-' });
    s.push_str(&e.unsigned_abs().to_string());
    s
}

/// `toPrecision(p)` of a finite value not below zero, without its sign.
pub fn precision(x: f64, p: usize) -> String {
    let (m, e) = if x == 0.0 {
        (vec![b'0'; p], 0)
    } else {
        let mut d = Decimal::exact(x);
        d.round(p as i64);
        (d.padded(p), d.point - 1)
    };
    let text = |b: &[u8]| b.iter().map(|&c| c as char).collect::<String>();
    if e < -6 || e >= p as i32 {
        let mut s = text(&m[..1]);
        if p != 1 {
            s.push('.');
            s.push_str(&text(&m[1..]));
        }
        s.push('e');
        s.push(if e > 0 { '+' } else { '-' });
        s.push_str(&e.unsigned_abs().to_string());
        return s;
    }
    if e == p as i32 - 1 {
        return text(&m);
    }
    if e >= 0 {
        let (a, b) = m.split_at(e as usize + 1);
        return format!("{}.{}", text(a), text(b));
    }
    format!("0.{}{}", "0".repeat((-(e + 1)) as usize), text(&m))
}

const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// The next double up from a finite `x` not below zero (V8's `Double::NextDouble`; -0 gives +0).
fn next_double(x: f64) -> f64 {
    if x == 0.0 && x.is_sign_negative() {
        return 0.0;
    }
    f64::from_bits(x.to_bits() + 1)
}

/// V8's `Double::Exponent`: `x = significand × 2^exponent` with a 53-bit significand.
fn exponent(x: f64) -> i32 {
    let biased = ((x.to_bits() >> 52) & 0x7ff) as i32;
    if biased == 0 { -1074 } else { biased - 1075 }
}

/// `Number.prototype.toString(radix)` of a finite number for a radix other than 10: V8's
/// `DoubleToRadixCString`. The fraction gets digits until they would be finer than the double's
/// precision (half the gap to the next double), the last one rounded to even; integer digits
/// below that precision (past 2^53) are printed as zeros.
pub fn radix(value: f64, radix: u32) -> String {
    let r = radix as f64;
    let negative = value < 0.0;
    let value = if negative { -value } else { value };
    let mut integer = value.floor();
    let mut fraction = value - integer;
    let mut delta = (0.5 * (next_double(value) - value)).max(next_double(0.0));
    let mut frac: Vec<u8> = Vec::new();
    if fraction >= delta {
        loop {
            fraction *= r;
            delta *= r;
            let digit = fraction as u32;
            frac.push(DIGITS[digit as usize]);
            fraction -= digit as f64;
            if (fraction > 0.5 || (fraction == 0.5 && digit & 1 == 1)) && fraction + delta > 1.0 {
                // Round up, carrying through the digits already written; past the first one
                // the carry reaches the integer part.
                loop {
                    match frac.pop() {
                        None => {
                            integer += 1.0;
                            break;
                        }
                        Some(c) => {
                            let d = (c as char).to_digit(36).expect("a digit") + 1;
                            if d < radix {
                                frac.push(DIGITS[d as usize]);
                                break;
                            }
                        }
                    }
                }
                break;
            }
            if fraction < delta {
                break;
            }
        }
    }
    let mut int: Vec<u8> = Vec::new();
    while exponent(integer / r) > 0 {
        integer /= r;
        int.push(b'0');
    }
    loop {
        let rem = integer % r;
        int.push(DIGITS[rem as usize]);
        integer = (integer - rem) / r;
        if integer <= 0.0 {
            break;
        }
    }
    if negative {
        int.push(b'-');
    }
    int.reverse();
    if !frac.is_empty() {
        int.push(b'.');
        int.extend_from_slice(&frac);
    }
    String::from_utf8(int).expect("ASCII")
}

/// An unsigned big integer, little-endian 32-bit limbs: what the exact expansion needs and no
/// more.
struct Big(Vec<u32>);

impl Big {
    fn from(n: u64) -> Big {
        Big(vec![n as u32, (n >> 32) as u32])
    }

    fn mul_small(&mut self, k: u32) {
        let mut carry = 0u64;
        for limb in self.0.iter_mut() {
            let v = *limb as u64 * k as u64 + carry;
            *limb = v as u32;
            carry = v >> 32;
        }
        if carry != 0 {
            self.0.push(carry as u32);
        }
    }

    fn mul_pow5(&mut self, mut k: u32) {
        // 5^13 is the largest power of 5 below 2^32.
        while k >= 13 {
            self.mul_small(1_220_703_125);
            k -= 13;
        }
        self.mul_small(5u32.pow(k));
    }

    fn shl(&mut self, bits: u32) {
        let (limbs, bits) = ((bits / 32) as usize, bits % 32);
        if bits != 0 {
            let mut carry = 0u32;
            for limb in self.0.iter_mut() {
                let v = *limb;
                *limb = v << bits | carry;
                carry = v >> (32 - bits);
            }
            if carry != 0 {
                self.0.push(carry);
            }
        }
        self.0.splice(0..0, core::iter::repeat_n(0, limbs));
    }

    /// The decimal digits, most significant first ("0" for zero).
    fn into_decimal(mut self) -> Vec<u8> {
        let mut chunks = Vec::new();
        loop {
            while self.0.last() == Some(&0) {
                self.0.pop();
            }
            if self.0.is_empty() {
                break;
            }
            let mut rem = 0u64;
            for limb in self.0.iter_mut().rev() {
                let v = rem << 32 | *limb as u64;
                *limb = (v / 1_000_000_000) as u32;
                rem = v % 1_000_000_000;
            }
            chunks.push(rem as u32);
        }
        let mut out = match chunks.pop() {
            Some(top) => top.to_string().into_bytes(),
            None => return b"0".to_vec(),
        };
        for c in chunks.iter().rev() {
            out.extend_from_slice(format!("{c:09}").as_bytes());
        }
        out
    }
}
