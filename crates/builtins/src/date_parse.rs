//! `Date.parse` and `new Date(string)`: the time value a string names, NaN for a string it does
//! not take. Taken are
//!
//! - the Date Time String Format (ISO 8601's extended format, as `toISOString` writes it):
//!   `YYYY`, `YYYY-MM` or `YYYY-MM-DD` (a year of six digits after `+` or `-` too, but not
//!   `-000000`), then optionally `THH:mm`, `THH:mm:ss` or `THH:mm:ss.s...` and `Z` or `±HH:mm`.
//!   A date alone is UTC, a date and time without an offset local time. As in V8, `t`, `z` and a
//!   space for `T` are taken, an offset without its colon, a fraction of any length (its first
//!   three digits count), a day up to 31 in any month (Feb 30 is Mar 1), and 24:00 for the end
//!   of a day;
//! - what `toString`, `toDateString` and `toUTCString` write: `Thu Jan 01 1970 00:00:00
//!   GMT+0000 (zone)` (the time, the offset and the zone each optional; without an offset local
//!   time, `GMT` alone UTC) and `Thu, 01 Jan 1970 00:00:00 GMT`. The weekday is not checked
//!   against the date, as in V8, and a year is unsigned digits.
//!
//! Anything else is NaN, where V8's fallback parser takes many more forms (`1970/01/01`,
//! `Jan 1 1970`).

use crate::date_time::{MONTHS, make_date, make_day, make_time, time_clip, utc};
use tsundere_core::native::Units;

/// A cursor over a string's units.
struct Scan<'a> {
    u: Units<'a>,
    at: usize,
}

impl Scan<'_> {
    fn peek(&self) -> Option<u16> {
        (self.at < self.u.len()).then(|| self.u.at(self.at))
    }

    fn done(&self) -> bool {
        self.at == self.u.len()
    }

    /// Takes `c` if it is next.
    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c as u16) {
            self.at += 1;
            return true;
        }
        false
    }

    /// Takes one of `cs` if it is next.
    fn eat_any(&mut self, cs: &[u8]) -> Option<u8> {
        let c = cs.iter().copied().find(|c| self.peek() == Some(*c as u16))?;
        self.at += 1;
        Some(c)
    }

    /// Exactly `n` digits.
    fn digits(&mut self, n: usize) -> Option<i64> {
        let mut v = 0i64;
        for _ in 0..n {
            let d = self.peek().filter(|c| (b'0' as u16..=b'9' as u16).contains(c))?;
            v = v * 10 + (d - b'0' as u16) as i64;
            self.at += 1;
        }
        Some(v)
    }

    /// One digit or more (at most 9 count; more is no year or day anything takes).
    fn number(&mut self) -> Option<(i64, usize)> {
        let start = self.at;
        let mut v = 0i64;
        while let Some(d) = self.peek().filter(|c| (b'0' as u16..=b'9' as u16).contains(c)) {
            if self.at - start < 9 {
                v = v * 10 + (d - b'0' as u16) as i64;
            }
            self.at += 1;
        }
        (self.at > start).then_some((v, self.at - start))
    }

    /// Three letters equal to `word`.
    fn word(&mut self, word: &str) -> bool {
        let w = word.as_bytes();
        if (0..w.len()).all(|i| self.at + i < self.u.len() && self.u.at(self.at + i) == w[i] as u16) {
            self.at += w.len();
            return true;
        }
        false
    }

    /// A month's three-letter name: its number 0..=11.
    fn month(&mut self) -> Option<i64> {
        let m = MONTHS.iter().position(|name| self.word(name))?;
        Some(m as i64)
    }
}

/// The time value `u` names, NaN if it is none of the forms taken.
pub(crate) fn parse(u: Units) -> f64 {
    let iso = Scan { u, at: 0 };
    match iso_date(iso).or_else(|| text_date(Scan { u, at: 0 })) {
        Some(t) => time_clip(t),
        None => f64::NAN,
    }
}

/// The time of day `HH:mm[:ss[.s...]]` (24:00 alone for the end of a day): its milliseconds.
fn clock(s: &mut Scan, fraction: bool) -> Option<f64> {
    let h = s.digits(2)?;
    if !s.eat(b':') {
        return None;
    }
    let m = s.digits(2)?;
    let (mut sec, mut ms) = (0, 0);
    if s.eat(b':') {
        sec = s.digits(2)?;
        if fraction && s.eat(b'.') {
            let start = s.at;
            let mut scale = 100;
            while let Some(d) = s.peek().filter(|c| (b'0' as u16..=b'9' as u16).contains(c)) {
                ms += (d - b'0' as u16) as i64 * scale;
                scale /= 10;
                s.at += 1;
            }
            if s.at == start {
                return None;
            }
        }
    }
    let end_of_day = h == 24 && m == 0 && sec == 0 && ms == 0;
    if (h > 23 && !end_of_day) || m > 59 || sec > 59 {
        return None;
    }
    Some(make_time(h as f64, m as f64, sec as f64, ms as f64))
}

/// A sign and `HH:mm` or `HHmm`: the offset of the time before it from UTC, in milliseconds.
fn offset(s: &mut Scan, colon: bool) -> Option<f64> {
    let sign = if s.eat_any(b"+-")? == b'-' { -1.0 } else { 1.0 };
    let h = s.digits(2)?;
    if colon {
        s.eat(b':');
    }
    let m = s.digits(2)?;
    if h > 23 || m > 59 {
        return None;
    }
    Some(sign * (h * 60 + m) as f64 * 60_000.0)
}

/// The Date Time String Format (see the module comment).
fn iso_date(mut s: Scan) -> Option<f64> {
    let year = match s.eat_any(b"+-") {
        Some(sign) => {
            let y = s.digits(6)?;
            if sign == b'-' && y == 0 {
                return None;
            }
            if sign == b'-' { -y } else { y }
        }
        None => s.digits(4)?,
    };
    let (mut month, mut day) = (1, 1);
    if s.eat(b'-') {
        month = s.digits(2)?;
        if s.eat(b'-') {
            day = s.digits(2)?;
        }
    }
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let date = make_day(year as f64, (month - 1) as f64, day as f64);
    if s.done() {
        return Some(make_date(date, 0.0));
    }
    s.eat_any(b"Tt ")?;
    let time = clock(&mut s, true)?;
    let local = make_date(date, time);
    let t = if s.eat_any(b"Zz").is_some() {
        local
    } else if s.done() {
        utc(local)
    } else {
        local - offset(&mut s, true)?
    };
    s.done().then_some(t)
}

/// What `toString`, `toDateString` and `toUTCString` write (see the module comment).
fn text_date(mut s: Scan) -> Option<f64> {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    DAYS.iter().find(|d| s.word(d))?;
    let (month, day, year);
    if s.eat(b',') {
        // toUTCString: `, DD Mmm YYYY HH:mm:ss GMT`.
        if !s.eat(b' ') {
            return None;
        }
        day = s.number()?.0;
        if !s.eat(b' ') {
            return None;
        }
        month = s.month()?;
        if !s.eat(b' ') {
            return None;
        }
        year = s.number()?.0;
    } else {
        // toString: ` Mmm DD YYYY ...`.
        if !s.eat(b' ') {
            return None;
        }
        month = s.month()?;
        if !s.eat(b' ') {
            return None;
        }
        day = s.number()?.0;
        if !s.eat(b' ') {
            return None;
        }
        year = s.number()?.0;
    }
    if !(1..=31).contains(&day) {
        return None;
    }
    let date = make_day(year as f64, month as f64, day as f64);
    let mut time = 0.0;
    let mut zone = None;
    if s.eat(b' ') {
        time = clock(&mut s, false)?;
        if s.eat(b' ') {
            if !s.word("GMT") {
                return None;
            }
            zone = Some(if matches!(s.peek(), Some(c) if c == b'+' as u16 || c == b'-' as u16) { offset(&mut s, false)? } else { 0.0 });
        }
    }
    if s.eat(b' ') {
        // The zone's name, which says nothing the offset does not.
        if !s.eat(b'(') {
            return None;
        }
        while s.peek().is_some_and(|c| c != b')' as u16) {
            s.at += 1;
        }
        if !s.eat(b')') {
            return None;
        }
    }
    if !s.done() {
        return None;
    }
    let local = make_date(date, time);
    Some(match zone {
        Some(off) => local - off,
        None => utc(local),
    })
}
