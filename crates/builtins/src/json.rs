//! `JSON`: `stringify` here, `parse` in `json_parse.rs`.
//!
//! `stringify` follows SerializeJSONProperty: `toJSON`, then the replacer function, then the
//! value by its type (a number through the VM's ToString, a string quoted, an array by index,
//! another object by its own enumerable properties or the replacer's list of names). It writes
//! one string as it goes; a member whose value serializes to nothing (undefined, a function) is
//! left out before its name is written. A cycle is V8's TypeError, with V8's description of the
//! path; nesting deeper than the native stack allows is the stack-overflow RangeError.

/// `JSON.parse`, which an embedder calls with no lookup of the global `JSON`.
pub use crate::json_parse::parse;
use tsundere_core::native::{Args, Cx, Handle, Name, StrBuf, Table, Throw, Units};

pub const JSON: Table =
    Table { methods: &[("parse", parse, 2), ("stringify", stringify, 3)], strings: &[("@@toStringTag", "JSON")], ..Table::EMPTY };

/// How a value on the stack was reached, for the message of a cycle: by an index or by a name.
enum Via {
    Root,
    Index(u64),
    Name(Handle),
}

/// The key a property is serialized under, made into a string only when JS sees it (`toJSON`,
/// the replacer function): an array's elements are read by index.
#[derive(Clone, Copy)]
enum Key<'k> {
    Index(u64),
    Name(&'k Handle),
}

struct State<'a> {
    replacer: Option<&'a Handle>,
    /// The replacer's names (its PropertyList), when it is an array.
    names: Option<Vec<Handle>>,
    gap: StrBuf,
    indent: StrBuf,
    /// The objects being serialized, outermost first, with how each was reached.
    stack: Vec<(Via, Handle)>,
    to_json: Name,
    out: StrBuf,
    /// What was thrown is the TypeError of a cycle (`enter`): `console.log`'s `%j` prints
    /// `[Circular]` for it.
    cycle: bool,
}

impl State<'_> {
    fn new(cx: &mut Cx) -> Self {
        State {
            replacer: None,
            names: None,
            gap: StrBuf::default(),
            indent: StrBuf::default(),
            stack: Vec::new(),
            to_json: cx.name("toJSON"),
            out: StrBuf::default(),
            cycle: false,
        }
    }
}

/// `JSON.stringify(value, replacer, space)`: the JSON text of `value`, or undefined when it has
/// none (undefined, a function).
pub fn stringify(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let mut st = State::new(cx);
    serialize(cx, &mut st, args.get(0), args.get(1), args.get(2))
}

/// `JSON.stringify(value)` for `console.log`'s `%j`: the text, `None` when there is none; what it
/// threw, and whether that is the TypeError of a cycle.
pub(crate) fn stringify_value(cx: &mut Cx, value: &Handle) -> Result<Option<Handle>, (Throw, bool)> {
    let mut st = State::new(cx);
    let none = Handle::undefined();
    match serialize(cx, &mut st, value, &none, &none) {
        Ok(s) if s.is_undefined() => Ok(None),
        Ok(s) => Ok(Some(s)),
        Err(t) => Err((t, st.cycle)),
    }
}

/// The steps of `JSON.stringify` after the state is made.
fn serialize<'a>(cx: &mut Cx, st: &mut State<'a>, value: &Handle, replacer: &'a Handle, space: &Handle) -> Result<Handle, Throw> {
    if replacer.is_callable() {
        st.replacer = Some(replacer);
    } else if replacer.is_array() {
        let mut names: Vec<Handle> = Vec::new();
        let len = cx.length_of_array_like(replacer)?;
        for k in 0..len {
            let v = cx.get_index(replacer, k)?;
            // Strings and numbers name properties, their wrappers too; anything else in the
            // list is ignored.
            let boxed = crate::wrapper::unbox(cx, &v).is_some_and(|p| p.is_string() || p.is_number());
            let name = if v.is_string() {
                v
            } else if v.is_number() || boxed {
                cx.to_string(&v)?
            } else {
                continue;
            };
            if !names.iter().any(|n| n.strict_equals(&name)) {
                names.push(name);
            }
        }
        st.names = Some(names);
    }
    // A wrapper of a number or a string counts as one (its `valueOf` / `toString` runs).
    let unboxed = match crate::wrapper::unbox(cx, space) {
        Some(p) if p.is_number() => Handle::number(cx.to_number(space)?),
        Some(p) if p.is_string() => cx.to_string(space)?,
        _ => space.clone(),
    };
    let space = &unboxed;
    if space.is_number() {
        let n = cx.to_integer_or_infinity(space)?.min(10.0);
        for _ in 0..n.max(0.0) as usize {
            st.gap.push_latin1(b" ");
        }
    } else if let Some(u) = space.as_units() {
        st.gap.push_units(slice(u, 0, u.len().min(10)));
    }
    // The holder `{"": value}` is what the replacer function gets as `this` for the top.
    let holder = match st.replacer {
        Some(_) => {
            let w = cx.object();
            let empty = cx.string("")?;
            cx.create_data_property(&w, &empty, value)?;
            w
        }
        None => Handle::undefined(),
    };
    let empty = cx.string("")?;
    match prepare(cx, st, &holder, Key::Name(&empty), value.clone())? {
        Some(v) => {
            write(cx, st, &v, Via::Root)?;
            cx.string_from(&st.out)
        }
        None => Ok(Handle::undefined()),
    }
}

/// The value SerializeJSONProperty serializes for `key` of `holder`, `value` being what it read
/// there: after `toJSON` (of an object) and the replacer function. `None` when it serializes to
/// nothing (undefined, a function, a symbol). Symbol keys are never listed (`Cx::own_keys`).
fn prepare(cx: &mut Cx, st: &State, holder: &Handle, key: Key, mut value: Handle) -> Result<Option<Handle>, Throw> {
    // A BigInt's `toJSON` is looked up too (on BigInt.prototype): what it returns is serialized.
    if value.is_object() || value.is_bigint() {
        let f = cx.get(&value, st.to_json)?;
        if f.is_callable() {
            let k = key_string(cx, key)?;
            value = cx.call(&f, &value, &[k])?;
        }
    }
    if let Some(r) = st.replacer {
        let k = key_string(cx, key)?;
        value = cx.call(r, holder, &[k, value])?;
    }
    // A wrapper serializes as what it wraps: a number's and a string's through ToNumber and
    // ToString (their `valueOf` / `toString` run), a boolean's as it is.
    if let Some(p) = crate::wrapper::unbox(cx, &value) {
        value = if p.is_number() {
            Handle::number(cx.to_number(&value)?)
        } else if p.is_string() {
            cx.to_string(&value)?
        } else if p.is_bool() || p.is_bigint() {
            p
        } else {
            value
        };
    }
    Ok(if value.is_undefined() || value.is_callable() || value.is_symbol() { None } else { Some(value) })
}

fn key_string(cx: &mut Cx, key: Key) -> Result<Handle, Throw> {
    match key {
        Key::Index(k) => cx.to_string(&Handle::integer(k as i64)),
        Key::Name(n) => Ok(n.clone()),
    }
}

/// Writes a value `prepare` kept.
fn write(cx: &mut Cx, st: &mut State, value: &Handle, via: Via) -> Result<(), Throw> {
    if value.is_null() {
        st.out.push_latin1(b"null");
    } else if let Some(b) = value.as_bool() {
        st.out.push_latin1(if b { b"true" } else { b"false" });
    } else if let Some(u) = value.as_units() {
        quote(&mut st.out, u);
    } else if let Some(x) = value.as_f64() {
        if x.is_finite() {
            cx.append_string(&mut st.out, value)?;
        } else {
            st.out.push_latin1(b"null");
        }
    } else if value.is_bigint() {
        return Err(cx.type_error("Do not know how to serialize a BigInt"));
    } else {
        // An object, not callable (`prepare`).
        enter(cx, st, value, via)?;
        let gap = !st.gap.is_empty();
        let stepback = st.indent.clone();
        st.indent.push_units(st.gap.units());
        if value.is_array() {
            write_array(cx, st, value, gap)?;
        } else {
            write_object(cx, st, value, gap)?;
        }
        st.indent = stepback;
        st.stack.pop();
    }
    Ok(())
}

/// A line break and the current indentation, between the members when there is a gap.
fn newline(st: &mut State, indent: bool) {
    st.out.push_latin1(b"\n");
    if indent {
        st.out.push_units(st.indent.units());
    }
}

fn write_array(cx: &mut Cx, st: &mut State, a: &Handle, gap: bool) -> Result<(), Throw> {
    let len = cx.length_of_array_like(a)?;
    st.out.push_latin1(b"[");
    for k in 0..len {
        if k > 0 {
            st.out.push_latin1(b",");
        }
        if gap {
            newline(st, true);
        }
        let v = cx.get_index(a, k)?;
        match prepare(cx, st, a, Key::Index(k), v)? {
            Some(v) => write(cx, st, &v, Via::Index(k))?,
            None => st.out.push_latin1(b"null"),
        }
    }
    if gap && len > 0 {
        st.out.push_latin1(b"\n");
        let outer = st.indent.len() - st.gap.len();
        push_prefix(st, outer);
    }
    st.out.push_latin1(b"]");
    Ok(())
}

fn write_object(cx: &mut Cx, st: &mut State, o: &Handle, gap: bool) -> Result<(), Throw> {
    let names = match &st.names {
        Some(list) => list.clone(),
        None => cx.own_keys(o),
    };
    st.out.push_latin1(b"{");
    let mut any = false;
    for name in names {
        let v = cx.get_key(o, &name)?;
        let Some(v) = prepare(cx, st, o, Key::Name(&name), v)? else { continue };
        if any {
            st.out.push_latin1(b",");
        }
        if gap {
            newline(st, true);
        }
        quote(&mut st.out, name.as_units().expect("a property name is a string"));
        st.out.push_latin1(if gap { b": " } else { b":" });
        write(cx, st, &v, Via::Name(name))?;
        any = true;
    }
    if gap && any {
        st.out.push_latin1(b"\n");
        let outer = st.indent.len() - st.gap.len();
        push_prefix(st, outer);
    }
    st.out.push_latin1(b"}");
    Ok(())
}

/// The first `n` units of the indentation (the enclosing level's).
fn push_prefix(st: &mut State, n: usize) {
    let u = st.indent.units();
    st.out.push_units(slice(u, 0, n));
}

/// Units `from..to` of `u`.
pub(crate) fn slice(u: Units<'_>, from: usize, to: usize) -> Units<'_> {
    match u {
        Units::Narrow(b) => Units::Narrow(&b[from..to]),
        Units::Wide(w) => Units::Wide(&w[from..to]),
    }
}

/// Puts an object on the stack: a TypeError when it is there already (a cycle), the
/// stack-overflow RangeError when the nesting is too deep for the native stack.
fn enter(cx: &mut Cx, st: &mut State, o: &Handle, via: Via) -> Result<(), Throw> {
    cx.check_stack()?;
    if let Some(start) = st.stack.iter().position(|(_, x)| x.strict_equals(o)) {
        let msg = circular(cx, st, start, &via)?;
        st.cycle = true;
        return Err(cx.type_error(&msg));
    }
    st.stack.push((via, o.clone()));
    Ok(())
}

/// V8's message for a cycle: the object it starts at, the path back to it (the first two
/// steps and the last, with "..." between when longer), the step that closes it.
fn circular(cx: &mut Cx, st: &State, start: usize, closing: &Via) -> Result<String, Throw> {
    let mut msg = String::from("Converting circular structure to JSON");
    let line = |cx: &mut Cx, i: usize| -> Result<String, Throw> {
        let (via, o) = &st.stack[i];
        Ok(format!("\n    |     {} -> object with constructor '{}'", via_text(cx, via)?, constructor_name(cx, o)?))
    };
    msg += &format!("\n    --> starting at object with constructor '{}'", constructor_name(cx, &st.stack[start].1)?);
    let n = st.stack.len();
    let mut i = start + 1;
    while i < n.min(start + 3) {
        msg += &line(cx, i)?;
        i += 1;
    }
    if n > i + 1 {
        msg += "\n    |     ...";
    }
    for j in i.max(n.saturating_sub(1))..n {
        msg += &line(cx, j)?;
    }
    msg += &format!("\n    --- {} closes the circle", via_text(cx, closing)?);
    Ok(msg)
}

fn via_text(cx: &mut Cx, via: &Via) -> Result<String, Throw> {
    Ok(match via {
        Via::Root => String::new(),
        Via::Index(k) => format!("index {k}"),
        Via::Name(n) => {
            let text = cx.to_rust_string(n)?;
            if text.is_empty() { "<anonymous>".to_string() } else { format!("property '{text}'") }
        }
    })
}

/// The name V8 gives an object's constructor: "Array" or "Object" (every other object is a
/// plain one); an error's kind.
fn constructor_name(cx: &mut Cx, o: &Handle) -> Result<String, Throw> {
    if o.is_array() {
        return Ok("Array".to_string());
    }
    if o.is_error()
        && let Some(p) = cx.prototype_of(o)
    {
        let name = cx.get(&p, Name::NAME)?;
        return cx.to_rust_string(&name);
    }
    Ok("Object".to_string())
}

/// QuoteJSONString: `"`, the units with `"`, `\` and the control characters escaped (the short
/// forms where JSON has them, `\u00XX` otherwise) and a lone surrogate as `\uDXXX`, `"`. The
/// units between two escapes are found in one scan and appended in one copy.
fn quote(out: &mut StrBuf, u: Units) {
    out.push_latin1(b"\"");
    match u {
        Units::Narrow(b) => {
            let mut run = 0;
            for (i, &c) in b.iter().enumerate() {
                if ESCAPED[c as usize] {
                    out.push_latin1(&b[run..i]);
                    escape(out, c as u16);
                    run = i + 1;
                }
            }
            out.push_latin1(&b[run..]);
        }
        Units::Wide(w) => {
            let (mut run, mut i) = (0, 0);
            while i < w.len() {
                let c = w[i];
                if c < 0x100 && ESCAPED[c as usize] {
                    out.push_units(Units::Wide(&w[run..i]));
                    escape(out, c);
                    run = i + 1;
                } else if (0xd800..0xe000).contains(&c) {
                    if c < 0xdc00 && i + 1 < w.len() && (0xdc00..0xe000).contains(&w[i + 1]) {
                        // A pair stays as it is.
                        i += 1;
                    } else {
                        out.push_units(Units::Wide(&w[run..i]));
                        hex_escape(out, c);
                        run = i + 1;
                    }
                }
                i += 1;
            }
            out.push_units(Units::Wide(&w[run..]));
        }
    }
    out.push_latin1(b"\"");
}

/// The units below 0x100 that QuoteJSONString escapes: `"`, `\` and the control characters.
const ESCAPED: [bool; 256] = {
    let mut t = [false; 256];
    let mut i = 0;
    while i < 0x20 {
        t[i] = true;
        i += 1;
    }
    t[0x22] = true;
    t[0x5c] = true;
    t
};

/// The escape of a unit `ESCAPED` marks.
fn escape(out: &mut StrBuf, c: u16) {
    match c {
        0x22 => out.push_latin1(b"\\\""),
        0x5c => out.push_latin1(b"\\\\"),
        0x08 => out.push_latin1(b"\\b"),
        0x0c => out.push_latin1(b"\\f"),
        0x0a => out.push_latin1(b"\\n"),
        0x0d => out.push_latin1(b"\\r"),
        0x09 => out.push_latin1(b"\\t"),
        _ => hex_escape(out, c),
    }
}

/// `\uXXXX`, lowercase.
fn hex_escape(out: &mut StrBuf, c: u16) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let d = |shift: u16| HEX[(c >> shift & 0xf) as usize];
    out.push_latin1(&[b'\\', b'u', d(12), d(8), d(4), d(0)]);
}
