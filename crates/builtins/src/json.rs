//! `JSON`: `stringify` here, `parse` in `json_parse.rs`.
//!
//! `stringify` follows SerializeJSONProperty: `toJSON`, then the replacer function, then the
//! value by its type (a number through the VM's ToString, a string quoted, an array by index,
//! another object by its own enumerable properties or the replacer's list of names). It writes
//! one string as it goes; a member whose value serializes to nothing (undefined, a function) is
//! left out before its name is written. A cycle is V8's TypeError, with V8's description of the
//! path; nesting deeper than the native stack allows is the stack-overflow RangeError.
//!
//! Each value these steps keep is written by `Cx::json_write`, which writes a primitive and walks
//! a plain object or array itself (no `toJSON` anywhere on its chain, data properties, no holes:
//! `native/cx_json.rs`) when there is no replacer, and hands back here (`JsonSteps`) whatever it
//! meets that is not: an object written member by member below (`write_object`, `write_array`),
//! a member's value to prepare.

/// `JSON.parse`, which an embedder calls with no lookup of the global `JSON`.
pub use crate::json_parse::parse;
use tsundere_core::native::{Args, Cx, Handle, JsonKey, JsonSteps, JsonVia, JsonWalk, Name, StrBuf, Table, Throw, Units, quote_json};

pub const JSON: Table =
    Table { methods: &[("parse", parse, 2), ("stringify", stringify, 3)], strings: &[("@@toStringTag", "JSON")], ..Table::EMPTY };

struct State<'a> {
    replacer: Option<&'a Handle>,
    /// The replacer's names (its PropertyList), when it is an array.
    names: Option<Vec<Handle>>,
    to_json: Name,
    /// What was thrown is the TypeError of a cycle (`enter`): `console.log`'s `%j` prints
    /// `[Circular]` for it.
    cycle: bool,
}

impl State<'_> {
    fn new(cx: &mut Cx) -> Self {
        State { replacer: None, names: None, to_json: cx.name("toJSON"), cycle: false }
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
    } else if cx.is_array(replacer)? {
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
    let mut gap = StrBuf::default();
    if space.is_number() {
        let n = cx.to_integer_or_infinity(space)?.min(10.0);
        for _ in 0..n.max(0.0) as usize {
            gap.push_latin1(b" ");
        }
    } else if let Some(u) = space.as_units() {
        gap.push_units(slice(u, 0, u.len().min(10)));
    }
    let mut walk = JsonWalk::new(gap, st.replacer.is_none() && st.names.is_none());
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
    match prepare(cx, st, &holder, JsonKey::Name(&empty), value.clone())? {
        Some(v) => {
            cx.json_write(&mut walk, &v, JsonVia::Root, st)?;
            cx.string_from(&walk.out)
        }
        None => Ok(Handle::undefined()),
    }
}

/// The value SerializeJSONProperty serializes for `key` of `holder`, `value` being what it read
/// there: after `toJSON` (of an object) and the replacer function. `None` when it serializes to
/// nothing (undefined, a function, a symbol). Symbol keys are never listed (`Cx::own_keys`).
fn prepare(cx: &mut Cx, st: &State, holder: &Handle, key: JsonKey, mut value: Handle) -> Result<Option<Handle>, Throw> {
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

fn key_string(cx: &mut Cx, key: JsonKey) -> Result<Handle, Throw> {
    match key {
        JsonKey::Index(k) => cx.to_string(&Handle::integer(k as i64)),
        JsonKey::Name(n) => Ok(n.clone()),
    }
}

impl JsonSteps for State<'_> {
    fn prepare(&mut self, cx: &mut Cx, holder: &Handle, key: JsonKey, value: Option<Handle>) -> Result<Option<Handle>, Throw> {
        let value = match (value, key) {
            (Some(v), _) => v,
            (None, JsonKey::Index(k)) => cx.get_index(holder, k)?,
            (None, JsonKey::Name(n)) => cx.get_key(holder, n)?,
        };
        prepare(cx, self, holder, key, value)
    }

    /// Writes a value `prepare` kept that `Cx::json_write` does not write: a BigInt, or an object
    /// (not callable: `prepare`) that is not plain, or that is on the stack already.
    fn write(&mut self, cx: &mut Cx, walk: &mut JsonWalk, value: &Handle, via: JsonVia) -> Result<(), Throw> {
        if value.is_bigint() {
            return Err(cx.type_error("Do not know how to serialize a BigInt"));
        }
        // IsArray: a proxy of an array is written as one, its length and elements read through it.
        let array = cx.is_array(value)?;
        enter(cx, self, walk, value, via)?;
        if array {
            write_array(cx, self, walk, value)?;
        } else {
            write_object(cx, self, walk, value)?;
        }
        walk.leave();
        Ok(())
    }
}

fn write_array(cx: &mut Cx, st: &mut State, walk: &mut JsonWalk, a: &Handle) -> Result<(), Throw> {
    let len = cx.length_of_array_like(a)?;
    let (gap, depth) = (walk.has_gap(), walk.depth());
    walk.out.push_latin1(b"[");
    for k in 0..len {
        if k > 0 {
            walk.out.push_latin1(b",");
        }
        if gap {
            walk.newline(depth);
        }
        let v = cx.get_index(a, k)?;
        match prepare(cx, st, a, JsonKey::Index(k), v)? {
            Some(v) => cx.json_write(walk, &v, JsonVia::Index(k), st)?,
            None => walk.out.push_latin1(b"null"),
        }
    }
    if gap && len > 0 {
        walk.newline(depth - 1);
    }
    walk.out.push_latin1(b"]");
    Ok(())
}

fn write_object(cx: &mut Cx, st: &mut State, walk: &mut JsonWalk, o: &Handle) -> Result<(), Throw> {
    let names = match &st.names {
        Some(list) => list.clone(),
        None => cx.own_keys(o),
    };
    let (gap, depth) = (walk.has_gap(), walk.depth());
    walk.out.push_latin1(b"{");
    let mut any = false;
    for name in names {
        let v = cx.get_key(o, &name)?;
        let Some(v) = prepare(cx, st, o, JsonKey::Name(&name), v)? else { continue };
        if any {
            walk.out.push_latin1(b",");
        }
        if gap {
            walk.newline(depth);
        }
        quote_json(&mut walk.out, name.as_units().expect("a property name is a string"));
        walk.out.push_latin1(if gap { b": " } else { b":" });
        cx.json_write(walk, &v, JsonVia::Name(name), st)?;
        any = true;
    }
    if gap && any {
        walk.newline(depth - 1);
    }
    walk.out.push_latin1(b"}");
    Ok(())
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
fn enter(cx: &mut Cx, st: &mut State, walk: &mut JsonWalk, o: &Handle, via: JsonVia) -> Result<(), Throw> {
    cx.check_stack()?;
    if let Some(start) = walk.stack().iter().position(|(_, x)| x.strict_equals(o)) {
        let msg = circular(cx, walk.stack(), start, &via)?;
        st.cycle = true;
        return Err(cx.type_error(&msg));
    }
    walk.enter(via, o.clone());
    Ok(())
}

/// V8's message for a cycle: the object it starts at, the path back to it (the first two
/// steps and the last, with "..." between when longer), the step that closes it.
fn circular(cx: &mut Cx, stack: &[(JsonVia, Handle)], start: usize, closing: &JsonVia) -> Result<String, Throw> {
    let mut msg = String::from("Converting circular structure to JSON");
    let line = |cx: &mut Cx, i: usize| -> Result<String, Throw> {
        let (via, o) = &stack[i];
        Ok(format!("\n    |     {} -> object with constructor '{}'", via_text(cx, via)?, constructor_name(cx, o)?))
    };
    msg += &format!("\n    --> starting at object with constructor '{}'", constructor_name(cx, &stack[start].1)?);
    let n = stack.len();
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

fn via_text(cx: &mut Cx, via: &JsonVia) -> Result<String, Throw> {
    Ok(match via {
        JsonVia::Root => String::new(),
        JsonVia::Index(k) => format!("index {k}"),
        JsonVia::Name(n) => {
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
