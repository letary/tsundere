//! `JSON.parse(text, reviver)`: the JSON grammar over the units of ToString(text), a SyntaxError
//! with V8's message and position on bad input. A number of few digits is computed as its digits
//! are read (`Parser::number`); any other goes through the VM's ToNumber of its text.
//!
//! The parser is compiled once for each width of a string's units (`Unit`), so reading a unit is
//! reading a slice.
//!
//! The parser is a loop with an explicit stack of the arrays and objects still open, as V8's
//! is: nesting depth is bounded by memory, not by the native stack. A reviver walks the result
//! recursively afterwards (InternalizeJSONProperty) and gets the context argument of "JSON.parse
//! source text access" (node 22 on): `{ source }` with the text of a primitive the reviver has not
//! replaced, `{}` otherwise. That needs the parse record of every value, which is only built
//! when there is a reviver.

use tsundere_core::native::{Args, Cx, ErrorKind, Handle, StrBuf, Throw, Units};

/// JSON Parse Record: a value as parsed, and what a reviver's context needs of it.
enum Record {
    /// A primitive and its source text, `from..to` in the units.
    Leaf(Handle, usize, usize),
    Array(Handle, Vec<Record>),
    /// An object and the records of its members (a repeated name keeps its last).
    Object(Handle, Vec<(Handle, Record)>),
}

impl Record {
    fn value(&self) -> &Handle {
        match self {
            Record::Leaf(v, ..) | Record::Array(v, _) | Record::Object(v, _) => v,
        }
    }
}

/// An array or an object still open, with the records of what it holds so far when they are
/// kept.
enum Frame {
    Array(Vec<Handle>, Vec<Record>),
    /// The object, the name of the member whose value comes next, the members' records.
    Object(Handle, Handle, Vec<(Handle, Record)>),
}

/// `JSON.parse(text, reviver)`.
pub fn parse(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let text = cx.to_string(args.get(0))?;
    let reviver = args.get(1);
    let keep = reviver.is_callable();
    let (value, record) = match text.as_units().expect("ToString makes a string") {
        Units::Narrow(u) => Parser { text: &text, u, pos: 0, keep }.parse(cx)?,
        Units::Wide(u) => Parser { text: &text, u, pos: 0, keep }.parse(cx)?,
    };
    if !keep {
        return Ok(value);
    }
    let root = cx.object();
    let empty = cx.string("")?;
    cx.create_data_property(&root, &empty, &value)?;
    let source = cx.string("source")?;
    internalize(cx, &Revive { reviver, text: &text, source }, &root, &empty, record.as_ref())
}

/// A unit of the text: a byte of a Latin-1 string, a UTF-16 code unit of another.
trait Unit: Copy {
    fn unit(self) -> u16;
    fn units(s: &[Self]) -> Units<'_>;
}

impl Unit for u8 {
    #[inline(always)]
    fn unit(self) -> u16 {
        self as u16
    }
    fn units(s: &[u8]) -> Units<'_> {
        Units::Narrow(s)
    }
}

impl Unit for u16 {
    #[inline(always)]
    fn unit(self) -> u16 {
        self
    }
    fn units(s: &[u16]) -> Units<'_> {
        Units::Wide(s)
    }
}

struct Parser<'t, U: Unit> {
    text: &'t Handle,
    u: &'t [U],
    pos: usize,
    /// Whether to build the parse records (there is a reviver).
    keep: bool,
}

const WHITESPACE: [u16; 4] = [0x20, 0x09, 0x0a, 0x0d];

/// 10^0 .. 10^22: the powers of ten a double holds exactly.
const POW10: [f64; 23] =
    [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22];

impl<U: Unit> Parser<'_, U> {
    #[inline(always)]
    fn peek(&self) -> Option<u16> {
        self.u.get(self.pos).map(|c| c.unit())
    }

    /// The unit at `i`, which is inside the text.
    #[inline(always)]
    fn at(&self, i: usize) -> u16 {
        self.u[i].unit()
    }

    fn skip_whitespace(&mut self) {
        while self.peek().is_some_and(|c| WHITESPACE.contains(&c)) {
            self.pos += 1;
        }
    }

    fn parse(&mut self, cx: &mut Cx) -> Result<(Handle, Option<Record>), Throw> {
        let mut stack: Vec<Frame> = Vec::new();
        loop {
            // A value.
            self.skip_whitespace();
            let start = self.pos;
            let (mut value, mut record) = match self.peek() {
                Some(0x22) => {
                    let s = self.string(cx)?;
                    self.leaf(s, start)
                }
                Some(c) if c == b'-' as u16 || is_digit(c) => {
                    let n = self.number(cx)?;
                    self.leaf(n, start)
                }
                Some(0x7b) => {
                    self.pos += 1;
                    self.skip_whitespace();
                    if self.peek() == Some(0x7d) {
                        self.pos += 1;
                        let o = cx.object();
                        let r = self.keep.then(|| Record::Object(o.clone(), Vec::new()));
                        (o, r)
                    } else {
                        let name = self.member_name(cx, "Expected property name or '}' in JSON")?;
                        stack.push(Frame::Object(cx.object(), name, Vec::new()));
                        continue;
                    }
                }
                Some(0x5b) => {
                    self.pos += 1;
                    self.skip_whitespace();
                    if self.peek() == Some(0x5d) {
                        self.pos += 1;
                        let a = cx.array(Vec::new());
                        let r = self.keep.then(|| Record::Array(a.clone(), Vec::new()));
                        (a, r)
                    } else {
                        stack.push(Frame::Array(Vec::new(), Vec::new()));
                        continue;
                    }
                }
                Some(0x74) => self.literal(cx, b"true", Handle::bool(true), start)?,
                Some(0x66) => self.literal(cx, b"false", Handle::bool(false), start)?,
                Some(0x6e) => self.literal(cx, b"null", Handle::null(), start)?,
                _ => return Err(self.unexpected(cx, self.pos)),
            };
            // The value completes what is open, until something expects another value.
            loop {
                self.skip_whitespace();
                let next = self.peek();
                match stack.last_mut() {
                    None => {
                        if next.is_some() {
                            return Err(self.error(cx, "Unexpected non-whitespace character after JSON", self.pos));
                        }
                        return Ok((value, record));
                    }
                    Some(Frame::Array(items, records)) => {
                        items.push(value);
                        records.extend(record);
                        match next {
                            Some(0x2c) => {
                                self.pos += 1;
                                break;
                            }
                            Some(0x5d) => self.pos += 1,
                            _ => return Err(self.error(cx, "Expected ',' or ']' after array element in JSON", self.pos)),
                        }
                    }
                    Some(Frame::Object(o, name, members)) => {
                        // CreateDataProperty: a repeated name takes the later value.
                        // CreateDataProperty: no setter runs, `__proto__` is an own member.
                        cx.create_data_property(o, name, &value)?;
                        if let Some(r) = record {
                            members.push((name.clone(), r));
                        }
                        match next {
                            Some(0x2c) => {
                                self.pos += 1;
                                self.skip_whitespace();
                                *name = self.member_name(cx, "Expected double-quoted property name in JSON")?;
                                break;
                            }
                            Some(0x7d) => self.pos += 1,
                            _ => return Err(self.error(cx, "Expected ',' or '}' after property value in JSON", self.pos)),
                        }
                    }
                }
                // The innermost array or object is complete.
                (value, record) = match stack.pop() {
                    Some(Frame::Array(items, records)) => {
                        let a = cx.array(items);
                        let r = self.keep.then(|| Record::Array(a.clone(), records));
                        (a, r)
                    }
                    Some(Frame::Object(o, _, members)) => {
                        let r = self.keep.then(|| Record::Object(o.clone(), members));
                        (o, r)
                    }
                    None => unreachable!("a frame was on the stack"),
                };
            }
        }
    }

    fn leaf(&self, v: Handle, start: usize) -> (Handle, Option<Record>) {
        let r = self.keep.then(|| Record::Leaf(v.clone(), start, self.pos));
        (v, r)
    }

    /// A member's name and the `:` after it (whitespace before the name is skipped).
    fn member_name(&mut self, cx: &mut Cx, expected: &str) -> Result<Handle, Throw> {
        if self.peek() != Some(0x22) {
            return Err(self.error(cx, expected, self.pos));
        }
        let name = self.string(cx)?;
        self.skip_whitespace();
        if self.peek() != Some(0x3a) {
            return Err(self.error(cx, "Expected ':' after property name in JSON", self.pos));
        }
        self.pos += 1;
        Ok(name)
    }

    /// `true`, `false` or `null`, the first unit already seen.
    fn literal(&mut self, cx: &mut Cx, word: &[u8], v: Handle, start: usize) -> Result<(Handle, Option<Record>), Throw> {
        for (i, &c) in word.iter().enumerate().skip(1) {
            match self.u.len() > self.pos + i {
                false => return Err(self.unexpected(cx, self.u.len())),
                true if self.at(self.pos + i) != c as u16 => return Err(self.unexpected(cx, self.pos + i)),
                true => {}
            }
        }
        self.pos += word.len();
        Ok(self.leaf(v, start))
    }

    /// A number: `-`? (`0` | [1-9][0-9]*) (`.` [0-9]+)? ([eE] [+-]? [0-9]+)?.
    ///
    /// Its digits are gathered as they are read: the significand as an integer and the power of
    /// ten it is scaled by. A significand of at most 2^53 scaled by at most 10^22 either way is
    /// two doubles that hold their values exactly, so the one multiplication or division rounds
    /// as ToNumber of the text does (the nearest double: Clinger's fast path). Any other number
    /// is the VM's ToNumber of the text.
    fn number(&mut self, cx: &mut Cx) -> Result<Handle, Throw> {
        let start = self.pos;
        let negative = self.peek() == Some(b'-' as u16);
        if negative {
            self.pos += 1;
            if !self.peek().is_some_and(is_digit) {
                return Err(self.error(cx, "No number after minus sign in JSON", self.pos));
            }
        }
        // The significand so far, whether it is still exact, and the digits after the point.
        let mut d = Digits { value: 0, exact: true };
        if self.peek() == Some(b'0' as u16) {
            self.pos += 1;
            // A leading zero is the whole integer part.
            if self.peek().is_some_and(is_digit) {
                return Err(self.unexpected(cx, self.pos));
            }
        } else {
            self.digits(&mut d);
        }
        let mut scale: i32 = 0;
        if self.peek() == Some(b'.' as u16) {
            self.pos += 1;
            if !self.peek().is_some_and(is_digit) {
                return Err(self.error(cx, "Unterminated fractional number in JSON", self.pos));
            }
            let from = self.pos;
            self.digits(&mut d);
            scale = -((self.pos - from).min(1 << 20) as i32);
        }
        if self.peek().is_some_and(|c| c == b'e' as u16 || c == b'E' as u16) {
            self.pos += 1;
            let minus = self.peek() == Some(b'-' as u16);
            if minus || self.peek() == Some(b'+' as u16) {
                self.pos += 1;
            }
            if !self.peek().is_some_and(is_digit) {
                return Err(self.error(cx, "Exponent part is missing a number in JSON", self.pos));
            }
            let mut e = Digits { value: 0, exact: true };
            self.digits(&mut e);
            // An exponent past any double's range leaves the fast path below.
            let e = if e.exact && e.value < 1 << 20 { e.value as i32 } else { 1 << 20 };
            scale += if minus { -e } else { e };
        }
        if d.exact && d.value <= 1 << 53 && (-22..=22).contains(&scale) {
            let m = d.value as f64;
            let x = if scale < 0 { m / POW10[-scale as usize] } else { m * POW10[scale as usize] };
            return Ok(Handle::number(if negative { -x } else { x }));
        }
        let s = cx.substring(self.text, start, self.pos);
        Ok(Handle::number(cx.to_number(&s)?))
    }

    /// Skips a run of digits, gathering them into `d`.
    #[inline(always)]
    fn digits(&mut self, d: &mut Digits) {
        while let Some(c) = self.peek().filter(|c| is_digit(*c)) {
            // 19 digits fit a u64; past that the value is no longer what the digits say.
            match d.value.checked_mul(10).and_then(|v| v.checked_add((c - b'0' as u16) as u64)) {
                Some(v) => d.value = v,
                None => d.exact = false,
            }
            self.pos += 1;
        }
    }

    /// A string, at its opening quote. Without escapes it is a substring of the text.
    fn string(&mut self, cx: &mut Cx) -> Result<Handle, Throw> {
        self.pos += 1;
        let start = self.pos;
        let mut built: Option<StrBuf> = None;
        let mut run = start;
        loop {
            let Some(c) = self.peek() else { return Err(self.error(cx, "Unterminated string in JSON", self.pos)) };
            match c {
                0x22 => break,
                0x5c => {
                    let b = built.get_or_insert_with(StrBuf::default);
                    b.push_units(U::units(&self.u[run..self.pos]));
                    self.pos += 1;
                    let Some(e) = self.peek() else { return Err(self.unexpected(cx, self.pos)) };
                    let unit = match e {
                        0x22 | 0x5c | 0x2f => e,
                        0x62 => 0x08,
                        0x66 => 0x0c,
                        0x6e => 0x0a,
                        0x72 => 0x0d,
                        0x74 => 0x09,
                        0x75 => {
                            let mut x = 0u16;
                            for i in 1..=4 {
                                let d = (self.pos + i < self.u.len()).then(|| self.at(self.pos + i)).and_then(hex_digit);
                                match d {
                                    Some(d) => x = x << 4 | d,
                                    None => return Err(self.error(cx, "Bad Unicode escape in JSON", self.pos + i)),
                                }
                            }
                            self.pos += 4;
                            x
                        }
                        _ => return Err(self.error(cx, "Bad escaped character in JSON", self.pos)),
                    };
                    b.push_unit(unit);
                    self.pos += 1;
                    run = self.pos;
                }
                0..0x20 => return Err(self.error(cx, "Bad control character in string literal in JSON", self.pos)),
                _ => self.pos += 1,
            }
        }
        let end = self.pos;
        self.pos += 1;
        match built {
            None => Ok(cx.substring(self.text, start, end)),
            Some(mut b) => {
                b.push_units(U::units(&self.u[run..end]));
                cx.string_from(&b)
            }
        }
    }

    /// The SyntaxError `msg` at `pos`, with its line and column as V8 counts them (`\r\n`, `\r`
    /// and `\n` each end a line).
    fn error(&self, cx: &mut Cx, msg: &str, pos: usize) -> Throw {
        let (mut line, mut line_start, mut i) = (1, 0, 0);
        while i < pos {
            let c = self.at(i);
            if c == 0x0d && i + 1 < pos && self.at(i + 1) == 0x0a {
                i += 1;
            }
            if c == 0x0d || c == 0x0a {
                line += 1;
                line_start = i + 1;
            }
            i += 1;
        }
        let column = pos - line_start + 1;
        cx.error(ErrorKind::Syntax, &format!("{msg} at position {pos} (line {line} column {column})"))
    }

    /// The SyntaxError for what is at `pos` where a value or a literal's next letter should be:
    /// the end, a number, a string, or V8's quote of the unit with the text around it.
    fn unexpected(&self, cx: &mut Cx, pos: usize) -> Throw {
        let n = self.u.len();
        if pos >= n {
            return cx.error(ErrorKind::Syntax, "Unexpected end of JSON input");
        }
        let c = self.at(pos);
        if c == 0x22 {
            return self.error(cx, "Unexpected string in JSON", pos);
        }
        if c == b'-' as u16 || is_digit(c) {
            return self.error(cx, "Unexpected number in JSON", pos);
        }
        let text = |from: usize, to: usize| String::from_utf16_lossy(&(from..to).map(|i| self.at(i)).collect::<Vec<u16>>());
        let all = text(0, n);
        if ["NaN", "Infinity", "undefined", "[object Object]"].contains(&all.as_str()) {
            return cx.error(ErrorKind::Syntax, &format!("\"{all}\" is not valid JSON"));
        }
        let token = text(pos, pos + 1);
        // V8 quotes up to 10 units on either side of the token, all of a text shorter than 21.
        const CONTEXT: usize = 10;
        let msg = if n < 2 * CONTEXT + 1 {
            format!("Unexpected token '{token}', \"{all}\" is not valid JSON")
        } else if pos < CONTEXT {
            format!("Unexpected token '{token}', \"{}\"... is not valid JSON", text(0, pos + CONTEXT))
        } else if pos < n - CONTEXT {
            format!("Unexpected token '{token}', ...\"{}\"... is not valid JSON", text(pos - CONTEXT, pos + CONTEXT))
        } else {
            format!("Unexpected token '{token}', ...\"{}\" is not valid JSON", text(pos - CONTEXT, n))
        };
        cx.error(ErrorKind::Syntax, &msg)
    }
}

/// The digits of a number read so far as an integer; not `exact` once they passed a u64.
struct Digits {
    value: u64,
    exact: bool,
}

#[inline(always)]
fn is_digit(c: u16) -> bool {
    (b'0' as u16..=b'9' as u16).contains(&c)
}

fn hex_digit(c: u16) -> Option<u16> {
    char::from_u32(c as u32)?.to_digit(16).map(|d| d as u16)
}

/// What every step of the reviver's walk shares.
struct Revive<'a> {
    reviver: &'a Handle,
    text: &'a Handle,
    /// "source", the context's key.
    source: Handle,
}

/// InternalizeJSONProperty(holder, name, reviver): the members of the value at `holder[name]`
/// revived first (each replaced by what the reviver returns for it), then the reviver called on
/// the value itself with its context. A reviver that returns undefined for a member deletes it;
/// for an array's element that is a hole, which the VM's arrays cannot have.
fn internalize(cx: &mut Cx, r: &Revive, holder: &Handle, name: &Handle, record: Option<&Record>) -> Result<Handle, Throw> {
    cx.check_stack()?;
    let val = cx.get_key(holder, name)?;
    // The record speaks for the value only while it is the value parsed there.
    let record = record.filter(|rec| rec.value().same_value(&val));
    let context = cx.object();
    if let Some(Record::Leaf(_, from, to)) = record {
        let s = cx.substring(r.text, *from, *to);
        cx.create_data_property(&context, &r.source, &s)?;
    }
    if val.is_array() {
        let items: &[Record] = match record {
            Some(Record::Array(_, items)) => items,
            _ => &[],
        };
        let len = cx.length_of_array_like(&val)?;
        for k in 0..len {
            let key = cx.to_string(&Handle::integer(k as i64))?;
            let v = internalize(cx, r, &val, &key, items.get(k as usize))?;
            // The element the reviver gave undefined for is deleted: a hole.
            if v.is_undefined() {
                cx.delete(&val, &key)?;
                continue;
            }
            cx.create_data_property(&val, &key, &v)?;
        }
    } else if val.is_object() {
        let members: &[(Handle, Record)] = match record {
            Some(Record::Object(_, members)) => members,
            _ => &[],
        };
        for key in cx.own_keys(&val) {
            let rec = members.iter().rev().find(|(n, _)| n.strict_equals(&key)).map(|(_, rec)| rec);
            let v = internalize(cx, r, &val, &key, rec)?;
            if v.is_undefined() {
                cx.delete(&val, &key)?;
            } else {
                cx.create_data_property(&val, &key, &v)?;
            }
        }
    }
    cx.call(r.reviver, holder, &[name.clone(), val, context])
}
