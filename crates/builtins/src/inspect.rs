//! node's `util.inspect` (lib/internal/util/inspect.js), what `console.log` prints a value that
//! is not a string as: the same steps and the same text for the shapes a program prints, with no
//! colors and node's default options (depth 2, `breakLength` 80 as `console` has it, `compact`
//! 3, 100 elements, 10,000 characters of a string).
//!
//! - **Objects** print their enumerable own keys and symbols (`{ a: 1, 'b-c': 2, Symbol(s): 3 }`),
//!   named by their constructor (`Foo { x: 1 }`, `[Object: null prototype] {}`) and their
//!   `Symbol.toStringTag` when it is not an own enumerable one (`Foo [Tag] {}`); an accessor is
//!   `[Getter]`, `[Setter]` or `[Getter/Setter]`, never run. Arrays show holes
//!   (`<2 empty items>`) and their other keys, Maps and Sets their entries (`Map(1) { 'a' => 1 }`),
//!   typed arrays their elements, an ArrayBuffer its bytes, a promise its state, a function its
//!   kind and name (`[class A extends B]`, `[AsyncFunction: f]`), a boxed primitive its value, a
//!   Date its ISO text, a RegExp its source, an error its `stack` (a stack that is frames only, as
//!   this engine's, after the error's `name: message`).
//! - **Strings** nested in a value are quoted as node quotes them (`'a'`, `"it's"`), with control
//!   characters escaped; a long one with line breaks splits into `+` lines.
//! - **Depth**: past two levels an object is `[Object]`, `[Array]`, `[Foo]`; a cycle is
//!   `[Circular *1]` with `<ref *1>` before the object it points back to.
//! - **Layout**: an object goes on one line when its entries fit in 80 columns
//!   (`reduce_to_single_string`), else one entry per line; an array of more than six entries is
//!   grouped in aligned columns (`group_array_elements`), numbers right-aligned.
//! - **A proxy** shows its target without running a trap; a revoked one is `<Revoked Proxy>`.
//!
//! Left out: `[util.inspect.custom]`, iterator previews (`[Map Entries]`), `showProxy`, the hidden
//! entries of typed arrays and functions that `%o` shows in node, and an arguments object's
//! `[Arguments]` (this engine's `arguments` is an array). Widths are counted in UTF-16 units where
//! node counts a wide character twice.

use crate::promise::State;
use tsundere_core::native::{Cx, FunctionKind, Handle, Throw, Units, WellKnown};

const BREAK_LENGTH: usize = 80;
const COMPACT: usize = 3;
const MAX_ARRAY_LENGTH: usize = 100;
const MAX_STRING_LENGTH: usize = 10_000;
const MIN_LINE_WIDTH: usize = 16;

/// The options a caller sets (node's `depth` and `showHidden`); the rest are node's defaults.
#[derive(Clone, Copy)]
pub(crate) struct Options {
    pub depth: usize,
    pub show_hidden: bool,
}

impl Options {
    /// `console.log`'s, `%O`'s.
    pub const DEFAULT: Options = Options { depth: 2, show_hidden: false };
}

/// What the inspection of one value keeps (node's `ctx`).
struct Ctx {
    opts: Options,
    /// The objects being printed, outermost first: one met again is a cycle.
    seen: Vec<Handle>,
    /// The objects a cycle points back to, numbered from 1.
    circular: Vec<Handle>,
    indentation: usize,
    /// The depth of the object entered last (`reduce_to_single_string`).
    current_depth: usize,
}

/// How the entries of an object are printed: keys and values, or an array's values.
#[derive(Clone, Copy, PartialEq)]
enum Entry {
    /// `key: value`.
    Property,
    /// An array's element: the value alone.
    Element,
    /// A key of an array or a typed array that is no index: `key: value`, grouped as elements.
    ArrayExtra,
}

/// The entries an object's kind prints before its keys.
enum Formatter {
    None,
    Array,
    Set(Vec<Handle>),
    Map(Vec<(Handle, Handle)>),
    Typed(usize),
    Buffer(usize),
    View(Handle, usize, usize),
    Promise(State, Handle),
    Weak,
}

/// `v` as node's `util.inspect(v, opts)` prints it.
pub(crate) fn inspect(cx: &mut Cx, v: &Handle, opts: Options) -> Result<String, Throw> {
    let mut ctx = Ctx { opts, seen: Vec::new(), circular: Vec::new(), indentation: 0, current_depth: 0 };
    format_value(cx, &mut ctx, v, 0, false)
}

/// Whether `%s` prints `v`, an object, by `inspect` (node's `hasBuiltInToString`): its `toString`
/// and its `Symbol.toPrimitive` are a builtin's, each found on an object whose constructor is
/// one of the realm's classes (a Date inspects, its `Symbol.toPrimitive` is `Date`'s). One with
/// either of its own or of its class's prints as `String(v)` does.
pub(crate) fn has_builtin_to_string(cx: &mut Cx, v: &Handle) -> Result<bool, Throw> {
    let mut v = v.clone();
    if let Some((target, revoked)) = v.proxy_target() {
        if revoked {
            return Ok(true);
        }
        v = target;
    }
    let to_primitive = Handle::well_known(WellKnown::ToPrimitive);
    if cx.get_key(&v, &to_primitive)?.is_callable()
        && let Some(owner) = owner_of(cx, &v, &to_primitive)?
        && !builtin_class_of(cx, &owner)?
    {
        return Ok(false);
    }
    if !cx.get(&v, "toString")?.is_callable() {
        return Ok(true);
    }
    let key = cx.string("toString")?;
    match owner_of(cx, &v, &key)? {
        Some(owner) if !owner.strict_equals(&v) => builtin_class_of(cx, &owner),
        Some(_) => Ok(false),
        None => Ok(true),
    }
}

/// The object on `v`'s chain, `v` first, that has `key` as an own property.
fn owner_of(cx: &mut Cx, v: &Handle, key: &Handle) -> Result<Option<Handle>, Throw> {
    let mut at = v.clone();
    loop {
        if cx.has_own(&at, key)? {
            return Ok(Some(at));
        }
        match cx.prototype_of(&at) {
            Some(p) => at = p,
            None => return Ok(None),
        }
    }
}

/// Whether `o`'s own `constructor` is one of the realm's classes, by its name.
fn builtin_class_of(cx: &mut Cx, o: &Handle) -> Result<bool, Throw> {
    let ctor_key = cx.string("constructor")?;
    let Some(d) = cx.own_property(o, &ctor_key)? else { return Ok(false) };
    let Some(f) = d.value.filter(|f| f.is_callable()) else { return Ok(false) };
    let name = cx.get(&f, "name")?;
    Ok(name.as_units().is_some_and(|u| BUILTIN_CLASSES.iter().any(|c| units_eq(u, c))))
}

/// The realm's classes (node's `builtInObjects`: the global names that are capitalised).
const BUILTIN_CLASSES: &[&str] = &[
    "AggregateError", "Array", "ArrayBuffer", "BigInt", "BigInt64Array", "BigUint64Array", "Boolean", "DataView", "Date", "Error", "EvalError",
    "Float32Array", "Float64Array", "Function", "Int16Array", "Int32Array", "Int8Array", "Iterator", "Map", "Number", "Object", "Promise", "Proxy",
    "RangeError", "ReferenceError", "RegExp", "Set", "String", "Symbol", "SyntaxError", "TypeError", "URIError", "Uint16Array", "Uint32Array",
    "Uint8Array", "Uint8ClampedArray", "WeakMap", "WeakRef", "WeakSet",
];

fn units_eq(u: Units, s: &str) -> bool {
    u.len() == s.len() && s.bytes().enumerate().all(|(i, b)| u.at(i) == b as u16)
}

fn units_vec(u: Units) -> Vec<u16> {
    (0..u.len()).map(|i| u.at(i)).collect()
}

/// A string handle's text, lone surrogates as U+FFFD (a name, a tag: printed as they are).
fn text(h: &Handle) -> String {
    h.as_units().map_or_else(String::new, |u| String::from_utf16_lossy(&units_vec(u)))
}

/// The length JS gives the text (UTF-16 units): what node measures lines with.
fn len16(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

fn format_value(cx: &mut Cx, ctx: &mut Ctx, v: &Handle, recurse: usize, typed_array: bool) -> Result<String, Throw> {
    if !v.is_object() {
        return format_primitive(cx, ctx, v);
    }
    cx.check_stack()?;
    let mut value = v.clone();
    if let Some((target, revoked)) = v.proxy_target() {
        if revoked {
            return Ok("<Revoked Proxy>".into());
        }
        value = target;
    }
    if ctx.seen.iter().any(|s| s.strict_equals(&value)) {
        let index = match ctx.circular.iter().position(|c| c.strict_equals(&value)) {
            Some(i) => i + 1,
            None => {
                ctx.circular.push(value.clone());
                ctx.circular.len()
            }
        };
        return Ok(format!("[Circular *{index}]"));
    }
    format_raw(cx, ctx, &value, recurse, typed_array)
}

fn format_primitive(cx: &mut Cx, ctx: &Ctx, v: &Handle) -> Result<String, Throw> {
    if let Some(u) = v.as_units() {
        let mut u = units_vec(u);
        let mut trailer = String::new();
        if u.len() > MAX_STRING_LENGTH {
            let remaining = u.len() - MAX_STRING_LENGTH;
            u.truncate(MAX_STRING_LENGTH);
            trailer = format!("... {remaining} more character{}", if remaining > 1 { "s" } else { "" });
        }
        // A long string is split after each line break, a line per `+`.
        if u.len() > MIN_LINE_WIDTH && (u.len() as isize) > BREAK_LENGTH as isize - ctx.indentation as isize - 4 {
            let mut lines = Vec::new();
            let mut start = 0;
            for i in 0..u.len() {
                if u[i] == b'\n' as u16 {
                    lines.push(str_escape(&u[start..=i]));
                    start = i + 1;
                }
            }
            if start < u.len() || lines.is_empty() {
                lines.push(str_escape(&u[start..]));
            }
            let sep = format!(" +\n{}", " ".repeat(ctx.indentation + 2));
            return Ok(lines.join(&sep) + &trailer);
        }
        return Ok(str_escape(&u) + &trailer);
    }
    if let Some(x) = v.as_f64() {
        return format_number(cx, x);
    }
    if v.is_bigint() {
        let s = cx.to_string(v)?;
        return Ok(text(&s) + "n");
    }
    if let Some(b) = v.as_bool() {
        return Ok(if b { "true" } else { "false" }.into());
    }
    if v.is_undefined() {
        return Ok("undefined".into());
    }
    if v.is_null() {
        return Ok("null".into());
    }
    // A symbol.
    let s = cx.symbol_string(v);
    Ok(text(&s))
}

/// A number as node prints it: ToString, but -0 keeps its sign.
fn format_number(cx: &mut Cx, x: f64) -> Result<String, Throw> {
    if x == 0.0 && x.is_sign_negative() {
        return Ok("-0".into());
    }
    let s = cx.to_string(&Handle::number(x))?;
    Ok(text(&s))
}

/// The escape of a code unit node writes (its `meta` table).
fn meta(c: u16) -> String {
    match c {
        8 => "\\b".into(),
        9 => "\\t".into(),
        10 => "\\n".into(),
        12 => "\\f".into(),
        13 => "\\r".into(),
        0x27 => "\\'".into(),
        0x5c => "\\\\".into(),
        _ => format!("\\x{c:02X}"),
    }
}

/// Text with the escapes node's `strEscapeSequencesReplacer` makes (a symbol's text, a key shown
/// in brackets): control characters, `'`, `\` and lone surrogates.
fn escape_sequences(u: &[u16], single_quote: bool) -> String {
    let mut out = String::with_capacity(u.len());
    let mut i = 0;
    while i < u.len() {
        let c = u[i];
        if (c == 0x27 && single_quote) || c == 0x5c || c < 0x20 || (0x7f..0xa0).contains(&c) {
            out.push_str(&meta(c));
        } else if (0xd800..0xe000).contains(&c) {
            if c <= 0xdbff && i + 1 < u.len() && (0xdc00..0xe000).contains(&u[i + 1]) {
                let cp = 0x10000 + (((c as u32) - 0xd800) << 10) + (u[i + 1] as u32 - 0xdc00);
                out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                i += 2;
                continue;
            }
            out.push_str(&format!("\\u{c:x}"));
        } else {
            out.push(char::from_u32(c as u32).unwrap_or('\u{fffd}'));
        }
        i += 1;
    }
    out
}

/// A string in quotes, as node writes one nested in a value (`strEscape`): single quotes, or
/// double quotes when it has a single quote and no double one, or backticks when it has both
/// and no backtick or `${`; then `\'` escaped.
fn str_escape(u: &[u16]) -> String {
    let has = |c: u8| u.contains(&(c as u16));
    let mut quote = '\'';
    if has(b'\'') {
        if !has(b'"') {
            quote = '"';
        } else if !has(b'`') && !u.windows(2).any(|w| w == [b'$' as u16, b'{' as u16]) {
            quote = '`';
        }
    }
    let mut out = String::with_capacity(u.len() + 2);
    out.push(quote);
    out.push_str(&escape_sequences(u, quote == '\''));
    out.push(quote);
    out
}

/// Whether a key prints bare (node's `keyStrRegExp`, `^[a-zA-Z_][a-zA-Z_0-9]*$`).
fn bare_key(u: &[u16]) -> bool {
    let word = |c: u16, first: bool| c < 0x80 && ((c as u8).is_ascii_alphabetic() || c == b'_' as u16 || (!first && (c as u8).is_ascii_digit()));
    !u.is_empty() && word(u[0], true) && u[1..].iter().all(|&c| word(c, false))
}

/// Whether a key is an array index (`^(0|[1-9][0-9]*)$`, below 2^32 - 1).
fn index_key(u: &[u16]) -> Option<u64> {
    if u.is_empty() || u.len() > 10 || (u[0] == b'0' as u16 && u.len() > 1) {
        return None;
    }
    let mut n = 0u64;
    for &c in u {
        if !(b'0' as u16..=b'9' as u16).contains(&c) {
            return None;
        }
        n = n * 10 + (c - b'0' as u16) as u64;
    }
    (n < u32::MAX as u64).then_some(n)
}

/// The name of `obj`'s class (node's `getConstructorName`): the `name` of the first `constructor`
/// up its chain, a data property that is a named function `obj` is an instance of. `None` when
/// the chain is only null (`[Object: null prototype]`).
fn constructor_name(cx: &mut Cx, obj: &Handle, recurse: usize, depth: usize) -> Result<Option<String>, Throw> {
    let key = cx.string("constructor")?;
    let mut at = Some(obj.clone());
    let mut first: Option<Option<Handle>> = None;
    while let Some(o) = at {
        if let Some(d) = cx.own_property(&o, &key)?
            && let Some(f) = d.value.filter(|f| f.is_callable())
        {
            let name = cx.get(&f, "name")?;
            if name.as_units().is_some_and(|u| u.len() > 0) {
                let instance = match cx.ordinary_has_instance(&f, obj) {
                    Ok(b) => b,
                    Err(t) => {
                        drop(cx.catch(t));
                        false
                    }
                };
                if instance {
                    return Ok(Some(text(&name)));
                }
            }
        }
        let next = cx.prototype_of(&o);
        if first.is_none() {
            first = Some(next.clone());
        }
        at = next;
    }
    let Some(Some(first)) = first else { return Ok(None) };
    // A chain with no constructor that ends in null further up.
    if recurse > depth {
        return Ok(Some("Object <Complex prototype>".into()));
    }
    Ok(Some(match constructor_name(cx, &first, recurse + 1, depth)? {
        Some(p) => format!("Object <{p}>"),
        None => "Object <[Object: null prototype] {}>".into(),
    }))
}

/// node's `getPrefix`: `Foo(2) [Tag] `.
fn prefix(constructor: &Option<String>, tag: &str, fallback: &str, size: &str) -> String {
    match constructor {
        None if !tag.is_empty() && fallback != tag => format!("[{fallback}{size}: null prototype] [{tag}] "),
        None => format!("[{fallback}{size}: null prototype] "),
        Some(c) if !tag.is_empty() && c != tag => format!("{c}{size} [{tag}] "),
        Some(c) => format!("{c}{size} "),
    }
}

/// The keys an object prints (node's `getKeys`): its enumerable own keys, then its enumerable
/// symbols; every own key with `show_hidden`. `no_index`: an array's, without its indices.
fn keys_of(cx: &mut Cx, ctx: &Ctx, value: &Handle, no_index: bool) -> Vec<Handle> {
    let mut keys = if ctx.opts.show_hidden {
        cx.own_property_keys(value)
    } else {
        let mut k = cx.own_keys(value);
        k.extend(cx.own_symbols(value, true));
        k
    };
    if no_index {
        keys.retain(|k| !k.as_units().is_some_and(|u| index_key(&units_vec(u)).is_some()));
    }
    keys
}

fn format_raw(cx: &mut Cx, ctx: &mut Ctx, value: &Handle, recurse: usize, typed_array: bool) -> Result<String, Throw> {
    let constructor = constructor_name(cx, value, recurse, ctx.opts.depth)?;
    let tag_key = Handle::well_known(WellKnown::ToStringTag);
    let tag = {
        let t = cx.get_key(value, &tag_key)?;
        let own = if ctx.opts.show_hidden { cx.has_own(value, &tag_key)? } else { cx.own_property(value, &tag_key)?.is_some_and(|d| d.enumerable == Some(true)) };
        if t.as_units().is_some() && !own { text(&t) } else { String::new() }
    };
    let mut base = String::new();
    let mut braces = [String::from("{"), String::from("}")];
    let mut entry = Entry::Property;
    let mut formatter = Formatter::None;
    let mut keys = Vec::new();
    let mut no_iterator = true;
    if constructor.is_none() || cx.has_property(value, &Handle::well_known(WellKnown::Iterator))? {
        no_iterator = false;
        if value.is_array() {
            let len = cx.length_of_array_like(value)?;
            let p = if constructor.as_deref() != Some("Array") || !tag.is_empty() { prefix(&constructor, &tag, "Array", &format!("({len})")) } else { String::new() };
            keys = keys_of(cx, ctx, value, true);
            braces = [format!("{p}["), "]".into()];
            if len == 0 && keys.is_empty() {
                return Ok(format!("{}]", braces[0]));
            }
            entry = Entry::ArrayExtra;
            formatter = Formatter::Array;
        } else if let Some(values) = crate::set::values_of(cx, value) {
            let p = prefix(&constructor, &tag, "Set", &format!("({})", values.len()));
            keys = keys_of(cx, ctx, value, false);
            if values.is_empty() && keys.is_empty() {
                return Ok(format!("{p}{{}}"));
            }
            braces = [format!("{p}{{"), "}".into()];
            formatter = Formatter::Set(values);
        } else if let Some(entries) = crate::map::entries_of(cx, value) {
            let p = prefix(&constructor, &tag, "Map", &format!("({})", entries.len()));
            keys = keys_of(cx, ctx, value, false);
            if entries.is_empty() && keys.is_empty() {
                return Ok(format!("{p}{{}}"));
            }
            braces = [format!("{p}{{"), "}".into()];
            formatter = Formatter::Map(entries);
        } else if let Some((_, len)) = cx.typed_array_info(value) {
            keys = keys_of(cx, ctx, value, true);
            let p = prefix(&constructor, &tag, "TypedArray", &format!("({len})"));
            braces = [format!("{p}["), "]".into()];
            if len == 0 && keys.is_empty() && !ctx.opts.show_hidden {
                return Ok(format!("{}]", braces[0]));
            }
            entry = Entry::ArrayExtra;
            formatter = Formatter::Typed(len);
        } else {
            no_iterator = true;
        }
    }
    if no_iterator {
        keys = keys_of(cx, ctx, value, false);
        if let Some(kind) = value.function_kind() {
            base = function_base(cx, value, kind, &constructor, &tag)?;
            if keys.is_empty() {
                return Ok(base);
            }
        } else if constructor.as_deref() == Some("Object") {
            if !tag.is_empty() {
                braces[0] = format!("{}{{", prefix(&constructor, &tag, "Object", ""));
            }
            if keys.is_empty() {
                return Ok(format!("{}}}", braces[0]));
            }
        } else if crate::regexp::is_regexp_object(cx, value) {
            let source = cx.get(value, "source")?;
            let source = cx.to_string(&source)?;
            let flags = cx.get(value, "flags")?;
            let flags = cx.to_string(&flags)?;
            base = format!("/{}/{}", text(&source), text(&flags));
            let p = prefix(&constructor, &tag, "RegExp", "");
            if p != "RegExp " {
                base = format!("{p}{base}");
            }
            if keys.is_empty() || recurse > ctx.opts.depth {
                return Ok(base);
            }
        } else if let Some(t) = crate::date::time_value(cx, value) {
            base = if t.is_nan() { "Invalid Date".into() } else { crate::date_time::iso_string(t) };
            let p = prefix(&constructor, &tag, "Date", "");
            if p != "Date " {
                base = format!("{p}{base}");
            }
            if keys.is_empty() {
                return Ok(base);
            }
        } else if value.is_error() {
            base = format_error(cx, ctx, value, &constructor, &tag, &mut keys)?;
            if keys.is_empty() {
                return Ok(base);
            }
        } else if let Some(len) = cx.array_buffer_len(value) {
            let p = prefix(&constructor, &tag, "ArrayBuffer", "");
            if !typed_array {
                formatter = Formatter::Buffer(len);
            } else if keys.is_empty() {
                return Ok(format!("{p}{{ byteLength: {len} }}"));
            }
            braces[0] = format!("{p}{{");
        } else if let Some((buffer, offset, len)) = crate::buffer::view_of(cx, value) {
            braces[0] = format!("{}{{", prefix(&constructor, &tag, "DataView", ""));
            formatter = Formatter::View(buffer, offset, len);
        } else if let Some((state, result)) = crate::promise::state_of(cx, value) {
            braces[0] = format!("{}{{", prefix(&constructor, &tag, "Promise", ""));
            formatter = Formatter::Promise(state, result);
        } else if let Some(class) = crate::weak::weak_class(cx, value) {
            braces[0] = format!("{}{{", prefix(&constructor, &tag, class, ""));
            formatter = Formatter::Weak;
        } else if let Some(p) = crate::wrapper::unbox(cx, value) {
            base = boxed_base(cx, ctx, &p, &constructor, &tag)?;
            if keys.is_empty() {
                return Ok(base);
            }
        } else {
            let p = prefix(&constructor, &tag, "Object", "");
            if keys.is_empty() {
                return Ok(format!("{p}{{}}"));
            }
            braces[0] = format!("{p}{{");
        }
    }
    if recurse > ctx.opts.depth {
        let p = prefix(&constructor, &tag, "Object", "");
        let name = &p[..p.len() - 1];
        return Ok(if constructor.is_some() { format!("[{name}]") } else { name.to_string() });
    }
    let recurse = recurse + 1;
    ctx.seen.push(value.clone());
    ctx.current_depth = recurse;
    let output = entries(cx, ctx, value, recurse, formatter, &keys, entry);
    ctx.seen.pop();
    let output = output?;
    if let Some(i) = ctx.circular.iter().position(|c| c.strict_equals(value)) {
        let reference = format!("<ref *{}>", i + 1);
        base = if base.is_empty() { reference } else { format!("{reference} {base}") };
    }
    // Grouping right-aligns the elements when the first ones are all numbers.
    let numeric = if entry == Entry::ArrayExtra && output.len() > 6 {
        let mut all = true;
        for i in 0..output.len() {
            let v = cx.get_index(value, i as u64)?;
            if !(v.is_number() || v.is_bigint()) {
                all = false;
                break;
            }
        }
        all
    } else {
        false
    };
    Ok(reduce_to_single_string(ctx, output, &base, &braces, entry, recurse, numeric))
}

/// The entries of an object: what its kind prints (`formatter`), then its keys.
fn entries(cx: &mut Cx, ctx: &mut Ctx, value: &Handle, recurse: usize, formatter: Formatter, keys: &[Handle], entry: Entry) -> Result<Vec<String>, Throw> {
    let mut output = match formatter {
        Formatter::None => Vec::new(),
        Formatter::Array => format_array(cx, ctx, value, recurse)?,
        Formatter::Set(values) => {
            let mut out = Vec::new();
            ctx.indentation += 2;
            let r: Result<(), Throw> = (|| {
                for v in values.iter().take(MAX_ARRAY_LENGTH) {
                    out.push(format_value(cx, ctx, v, recurse, false)?);
                }
                Ok(())
            })();
            ctx.indentation -= 2;
            r?;
            if values.len() > MAX_ARRAY_LENGTH {
                out.push(remaining_text(values.len() - MAX_ARRAY_LENGTH));
            }
            out
        }
        Formatter::Map(pairs) => {
            let mut out = Vec::new();
            ctx.indentation += 2;
            let r: Result<(), Throw> = (|| {
                for (k, v) in pairs.iter().take(MAX_ARRAY_LENGTH) {
                    let k = format_value(cx, ctx, k, recurse, false)?;
                    let v = format_value(cx, ctx, v, recurse, false)?;
                    out.push(format!("{k} => {v}"));
                }
                Ok(())
            })();
            ctx.indentation -= 2;
            r?;
            if pairs.len() > MAX_ARRAY_LENGTH {
                out.push(remaining_text(pairs.len() - MAX_ARRAY_LENGTH));
            }
            out
        }
        Formatter::Typed(len) => {
            let mut out = Vec::new();
            for i in 0..len.min(MAX_ARRAY_LENGTH) {
                let v = cx.get_index(value, i as u64)?;
                out.push(format_primitive(cx, ctx, &v)?);
            }
            if len > MAX_ARRAY_LENGTH {
                out.push(remaining_text(len - MAX_ARRAY_LENGTH));
            }
            out
        }
        Formatter::Buffer(len) => {
            let shown = len.min(MAX_ARRAY_LENGTH);
            let hex = cx.with_buffer(value, |b| b[..shown].iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")).unwrap_or_default();
            let mut s = format!("[Uint8Contents]: <{hex}");
            if len > MAX_ARRAY_LENGTH {
                let more = len - MAX_ARRAY_LENGTH;
                s += &format!(" ... {more} more byte{}", if more > 1 { "s" } else { "" });
            }
            s.push('>');
            vec![s, format!("[byteLength]: {len}")]
        }
        Formatter::View(buffer, offset, len) => {
            ctx.indentation += 2;
            let b = format_value(cx, ctx, &buffer, recurse, false);
            ctx.indentation -= 2;
            vec![format!("[byteLength]: {len}"), format!("[byteOffset]: {offset}"), format!("[buffer]: {}", b?)]
        }
        Formatter::Promise(State::Pending, _) => vec!["<pending>".into()],
        Formatter::Promise(state, result) => {
            ctx.indentation += 2;
            let s = format_value(cx, ctx, &result, recurse, false);
            ctx.indentation -= 2;
            let s = s?;
            vec![if state == State::Rejected { format!("<rejected> {s}") } else { s }]
        }
        Formatter::Weak => vec!["<items unknown>".into()],
    };
    for k in keys {
        output.push(format_property(cx, ctx, value, recurse, k, entry)?);
    }
    Ok(output)
}

fn remaining_text(n: usize) -> String {
    format!("... {n} more item{}", if n > 1 { "s" } else { "" })
}

/// An array's elements (node's `formatArray`, `formatSpecialArray` from its first hole on).
fn format_array(cx: &mut Cx, ctx: &mut Ctx, value: &Handle, recurse: usize) -> Result<Vec<String>, Throw> {
    let len = cx.length_of_array_like(value)?;
    let max = len.min(MAX_ARRAY_LENGTH as u64) as usize;
    let mut output = Vec::new();
    for i in 0..max {
        let key = Handle::integer(i as i64);
        if !cx.has_own(value, &key)? {
            return format_holes(cx, ctx, value, recurse, len, max, output, i);
        }
        output.push(format_property(cx, ctx, value, recurse, &key, Entry::Element)?);
    }
    if len > max as u64 {
        output.push(remaining_text((len - max as u64) as usize));
    }
    Ok(output)
}

/// The rest of an array with holes from index `i` on: each run of holes `<n empty items>`.
#[allow(clippy::too_many_arguments)]
fn format_holes(cx: &mut Cx, ctx: &mut Ctx, value: &Handle, recurse: usize, len: u64, max: usize, mut output: Vec<String>, i: usize) -> Result<Vec<String>, Throw> {
    let keys = cx.own_keys(value);
    let mut index = i as u64;
    let mut k = i;
    while k < keys.len() && output.len() < max {
        let Some(u) = keys[k].as_units() else { break };
        let Some(at) = index_key(&units_vec(u)) else { break };
        if at != index {
            let empty = at - index;
            output.push(format!("<{empty} empty item{}>", if empty > 1 { "s" } else { "" }));
            index = at;
            if output.len() == max {
                break;
            }
        }
        output.push(format_property(cx, ctx, value, recurse, &keys[k], Entry::Element)?);
        index += 1;
        k += 1;
    }
    let remaining = len - index;
    if output.len() != max {
        if remaining > 0 {
            output.push(format!("<{remaining} empty item{}>", if remaining > 1 { "s" } else { "" }));
        }
    } else if remaining > 0 {
        output.push(remaining_text(remaining as usize));
    }
    Ok(output)
}

/// One entry: a property (`key: value`, an accessor never run) or an element.
fn format_property(cx: &mut Cx, ctx: &mut Ctx, value: &Handle, recurse: usize, key: &Handle, entry: Entry) -> Result<String, Throw> {
    let (val, get, set, enumerable) = match cx.own_property(value, key)? {
        Some(d) => (d.value, d.get.filter(|g| !g.is_undefined()), d.set.filter(|s| !s.is_undefined()), d.enumerable != Some(false)),
        None => (Some(cx.get_key(value, key)?), None, None, true),
    };
    let s = match val.filter(|v| !v.is_undefined()) {
        Some(v) => {
            ctx.indentation += 2;
            let s = format_value(cx, ctx, &v, recurse, false);
            ctx.indentation -= 2;
            s?
        }
        None if get.is_some() => if set.is_some() { "[Getter/Setter]" } else { "[Getter]" }.into(),
        None if set.is_some() => "[Setter]".into(),
        None => "undefined".into(),
    };
    if entry == Entry::Element {
        return Ok(s);
    }
    let name = if key.is_symbol() {
        let t = cx.symbol_string(key);
        let t = escape_sequences(&t.as_units().map(units_vec).unwrap_or_default(), true);
        if enumerable { t } else { format!("[{t}]") }
    } else {
        let u = key.as_units().map(units_vec).unwrap_or_default();
        if u == "__proto__".encode_utf16().collect::<Vec<_>>() {
            "['__proto__']".into()
        } else if !enumerable {
            format!("[{}]", escape_sequences(&u, true))
        } else if bare_key(&u) {
            String::from_utf16_lossy(&u)
        } else {
            str_escape(&u)
        }
    };
    Ok(format!("{name}: {s}"))
}

/// A function's text (node's `getFunctionBase`, `getClassBase`).
fn function_base(cx: &mut Cx, value: &Handle, kind: FunctionKind, constructor: &Option<String>, tag: &str) -> Result<String, Throw> {
    if kind == FunctionKind::Class {
        let key = cx.string("name")?;
        let name = if cx.has_own(value, &key)? { cx.get(value, "name")? } else { Handle::undefined() };
        let name = match name.as_units() {
            Some(u) if u.len() > 0 => text(&name),
            _ => "(anonymous)".into(),
        };
        let mut base = format!("class {name}");
        if let Some(c) = constructor
            && c != "Function"
        {
            base += &format!(" [{c}]");
        }
        if !tag.is_empty() && constructor.as_deref() != Some(tag) {
            base += &format!(" [{tag}]");
        }
        if constructor.is_some() {
            if let Some(parent) = cx.prototype_of(value) {
                let parent_name = cx.get(&parent, "name")?;
                if parent_name.as_units().is_some_and(|u| u.len() > 0) {
                    base += &format!(" extends {}", text(&parent_name));
                }
            }
        } else {
            base += " extends [null prototype]";
        }
        return Ok(format!("[{base}]"));
    }
    let ty = match kind {
        FunctionKind::Generator => "GeneratorFunction",
        FunctionKind::Async => "AsyncFunction",
        FunctionKind::AsyncGenerator => "AsyncGeneratorFunction",
        _ => "Function",
    };
    let mut base = format!("[{ty}");
    if constructor.is_none() {
        base += " (null prototype)";
    }
    let name = cx.get(value, "name")?;
    if name.as_units().is_some_and(|u| u.len() == 0) {
        base += " (anonymous)";
    } else {
        let s = cx.to_string(&name)?;
        base += &format!(": {}", text(&s));
    }
    base.push(']');
    if let Some(c) = constructor
        && c != ty
    {
        base += &format!(" {c}");
    }
    if !tag.is_empty() && constructor.as_deref() != Some(tag) {
        base += &format!(" [{tag}]");
    }
    Ok(base)
}

/// A boxed primitive (node's `getBoxedBase`): `[Number: 3]`, `[String: 'ab']`.
fn boxed_base(cx: &mut Cx, ctx: &Ctx, p: &Handle, constructor: &Option<String>, tag: &str) -> Result<String, Throw> {
    let ty = if p.is_number() {
        "Number"
    } else if p.is_string() {
        "String"
    } else if p.is_bool() {
        "Boolean"
    } else if p.is_bigint() {
        "BigInt"
    } else {
        "Symbol"
    };
    let mut base = format!("[{ty}");
    if constructor.as_deref() != Some(ty) {
        match constructor {
            None => base += " (null prototype)",
            Some(c) => base += &format!(" ({c})"),
        }
    }
    base += &format!(": {}]", format_primitive(cx, ctx, p)?);
    if !tag.is_empty() && constructor.as_deref() != Some(tag) {
        base += &format!(" [{tag}]");
    }
    Ok(base)
}

/// An error (node's `formatError`): its `stack`, bracketed when it has no frames, its class put
/// in front where `name` does not say it (`improveStack`), indented to where it is printed. This
/// engine's `stack` of a thrown error is its frames only: the error's `name: message` goes first.
fn format_error(cx: &mut Cx, ctx: &Ctx, err: &Handle, constructor: &Option<String>, tag: &str, keys: &mut Vec<Handle>) -> Result<String, Throw> {
    let name_v = cx.get(err, "name")?;
    let name = if name_v.is_nullish() { "Error".to_string() } else { text(&cx.to_string(&name_v)?) };
    // `Error.prototype.toString`'s text.
    let header = {
        let n = if name_v.is_undefined() { "Error".to_string() } else { text(&cx.to_string(&name_v)?) };
        let m = cx.get(err, "message")?;
        let m = if m.is_undefined() { String::new() } else { text(&cx.to_string(&m)?) };
        match (n.is_empty(), m.is_empty()) {
            (true, _) => m,
            (_, true) => n,
            _ => format!("{n}: {m}"),
        }
    };
    let stack_v = cx.get(err, "stack")?;
    let mut stack = if stack_v.to_boolean() { text(&cx.to_string(&stack_v)?) } else { header.clone() };
    if stack.starts_with("    at ") {
        stack = format!("{header}\n{stack}");
    }
    // `name`, `message` and `stack` keys that the stack says already.
    if !ctx.opts.show_hidden && !keys.is_empty() {
        for k in ["name", "message", "stack"] {
            if let Some(i) = keys.iter().position(|h| h.as_units().is_some_and(|u| units_eq(u, k))) {
                let v = cx.get(err, k)?;
                let v = text(&cx.to_string(&v)?);
                if stack.contains(&v) {
                    keys.remove(i);
                }
            }
        }
    }
    let has = |keys: &[Handle], k: &str| keys.iter().any(|h| h.as_units().is_some_and(|u| units_eq(u, k)));
    let cause = cx.string("cause")?;
    if cx.has_property(err, &cause)? && !has(keys, "cause") {
        keys.push(cause);
    }
    let errors = cx.get(err, "errors")?;
    if errors.is_array() && !has(keys, "errors") {
        keys.push(cx.string("errors")?);
    }
    // improveStack: the class where the stack names another.
    let len = name.len();
    if constructor.is_none() || (name.ends_with("Error") && stack.starts_with(&name) && (stack.len() == len || matches!(stack.as_bytes()[len], b':' | b'\n'))) {
        let mut fallback = "Error".to_string();
        let mut len = len;
        if constructor.is_none() {
            let start: String = stack.chars().take_while(|c| c.is_ascii_alphanumeric() || " _[]()-".contains(*c)).collect();
            let start = start.trim_end().to_string();
            len = start.len();
            fallback = if start.is_empty() { "Error".into() } else { start };
        }
        let p = prefix(constructor, tag, &fallback, "");
        let p = &p[..p.len() - 1];
        if name != p {
            stack = if p.contains(&name) {
                if len == 0 { format!("{p}: {stack}") } else { format!("{p}{}", &stack[len..]) }
            } else {
                format!("{p} [{name}]{}", &stack[len..])
            };
        }
    }
    let message = cx.get(err, "message")?;
    let message = if message.to_boolean() { text(&cx.to_string(&message)?) } else { String::new() };
    let pos = if message.is_empty() { None } else { stack.find(&message).filter(|&p| p != 0).map(|p| p + message.len()) };
    let frames = stack[pos.unwrap_or(0)..].find("\n    at");
    if frames.is_none() {
        stack = format!("[{stack}]");
    }
    if ctx.indentation != 0 {
        stack = stack.replace('\n', &format!("\n{}", " ".repeat(ctx.indentation)));
    }
    Ok(stack)
}

/// The entries in one line when they fit (node's `reduceToSingleString`), else one per line;
/// an array's grouped first.
fn reduce_to_single_string(ctx: &Ctx, mut output: Vec<String>, base: &str, braces: &[String; 2], entry: Entry, recurse: usize, numeric: bool) -> String {
    let entries = output.len();
    if entry == Entry::ArrayExtra && entries > 6 {
        output = group_array_elements(ctx, output, numeric);
    }
    let base_sp = if base.is_empty() { String::new() } else { format!("{base} ") };
    if ctx.current_depth.saturating_sub(recurse) < COMPACT && entries == output.len() {
        let start = output.len() + ctx.indentation + len16(&braces[0]) + len16(base) + 10;
        if below_break_length(&output, start, base) {
            let joined = output.join(", ");
            if !joined.contains('\n') {
                return format!("{base_sp}{} {joined} {}", braces[0], braces[1]);
            }
        }
    }
    let indentation = format!("\n{}", " ".repeat(ctx.indentation));
    format!("{base_sp}{}{indentation}  {}{indentation}{}", braces[0], output.join(&format!(",{indentation}  ")), braces[1])
}

fn below_break_length(output: &[String], start: usize, base: &str) -> bool {
    let mut total = output.len() + start;
    if total + output.len() > BREAK_LENGTH {
        return false;
    }
    for o in output {
        total += len16(o);
        if total > BREAK_LENGTH {
            return false;
        }
    }
    base.is_empty() || !base.contains('\n')
}

/// An array's entries in aligned columns (node's `groupArrayElements`), when they are short
/// and alike enough: numbers right-aligned (`numeric`), anything else left-aligned.
fn group_array_elements(ctx: &Ctx, output: Vec<String>, numeric: bool) -> Vec<String> {
    let mut total_length = 0usize;
    let mut max_length = 0usize;
    let mut output_length = output.len();
    if MAX_ARRAY_LENGTH < output.len() {
        // The "... more items" entry is not grouped.
        output_length -= 1;
    }
    const SEPARATOR_SPACE: usize = 2;
    let data_len: Vec<usize> = output[..output_length].iter().map(|s| len16(s)).collect();
    for &len in &data_len {
        total_length += len + SEPARATOR_SPACE;
        max_length = max_length.max(len);
    }
    let actual_max = max_length + SEPARATOR_SPACE;
    if actual_max * 3 + ctx.indentation < BREAK_LENGTH && (total_length as f64 / actual_max as f64 > 5.0 || max_length <= 6) {
        let approx_char_heights = 2.5;
        let average_bias = (actual_max as f64 - total_length as f64 / output.len() as f64).sqrt();
        let biased_max = (actual_max as f64 - 3.0 - average_bias).max(1.0);
        let columns = ((approx_char_heights * biased_max * output_length as f64).sqrt() / biased_max)
            .round()
            .min(((BREAK_LENGTH - ctx.indentation) / actual_max) as f64)
            .min((COMPACT * 4) as f64)
            .min(15.0) as usize;
        if columns <= 1 {
            return output;
        }
        let mut max_line_length = Vec::with_capacity(columns);
        for i in 0..columns {
            let mut line_length = 0;
            let mut j = i;
            while j < output.len() {
                if let Some(&l) = data_len.get(j) {
                    line_length = line_length.max(l);
                }
                j += columns;
            }
            max_line_length.push(line_length + SEPARATOR_SPACE);
        }
        let pad = |s: String, width: usize, start: bool| {
            let fill = " ".repeat(width.saturating_sub(len16(&s)));
            if start { fill + &s } else { s + &fill }
        };
        let mut tmp = Vec::new();
        let mut i = 0;
        while i < output_length {
            let max = (i + columns).min(output_length);
            let mut line = String::new();
            let mut j = i;
            while j < max - 1 {
                line += &pad(format!("{}, ", output[j]), max_line_length[j - i], numeric);
                j += 1;
            }
            if numeric {
                line += &pad(output[j].clone(), max_line_length[j - i] - SEPARATOR_SPACE, true);
            } else {
                line += &output[j];
            }
            tmp.push(line);
            i += columns;
        }
        if MAX_ARRAY_LENGTH < output.len() {
            tmp.push(output[output_length].clone());
        }
        return tmp;
    }
    output
}
