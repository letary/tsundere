//! `console`: `log`, `info` and `debug` write a line to stdout, `error` and `warn` to stderr.
//!
//! The line is node's `util.format` of the arguments: a first string argument with more
//! arguments after it has its `%s %d %i %f %c %o %O %j %%` substituted, then the rest follow,
//! joined by a space. A string prints as it is; anything else as node's inspector shows it
//! (`inspect`: `{ a: 1 }`, `[ 1, 2, 3 ]`, `Map(1) { 'a' => 1 }`, a number as ToString except -0).
//! `%s` prints a number, a BigInt, a symbol and an object with a `toString` of its own class as
//! `String(v)` would, and any other object inspected one level deep; `%d %i %f` convert (NaN
//! for a symbol); `%O` inspects as a plain argument, `%o` four levels deep with the hidden keys;
//! `%j` is the argument's `JSON.stringify` (`undefined` when it has none, `[Circular]` for a
//! cycle).

use crate::global::{parse_float_units, parse_int_units};
use crate::inspect::{Options, has_builtin_to_string, inspect};
use crate::string::{part, units};
use tsundere_core::native::{Args, Cx, Handle, StrBuf, Table, Throw};
use std::io::Write;

pub const CONSOLE: Table = Table {
    methods: &[("debug", log, 0), ("error", error, 0), ("info", log, 0), ("log", log, 0), ("warn", error, 0)],
    strings: &[("@@toStringTag", "console")],
    ..Table::EMPTY
};

/// `console.log` / `info` / `debug`: the formatted line on stdout.
pub fn log(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let line = format(cx, args)?;
    // Errors are ignored, as `print` does: a reader that has gone must not end the program.
    let _ = writeln!(std::io::stdout(), "{line}");
    Ok(Handle::undefined())
}

/// `console.error` / `warn`: the formatted line on stderr.
pub fn error(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let line = format(cx, args)?;
    let _ = writeln!(std::io::stderr(), "{line}");
    Ok(Handle::undefined())
}

/// A number as node's inspector prints it: ToString, but -0 keeps its sign.
fn push_number(cx: &mut Cx, b: &mut StrBuf, x: f64) -> Result<(), Throw> {
    if x == 0.0 && x.is_sign_negative() {
        b.push_latin1(b"-0");
        return Ok(());
    }
    cx.append_string(b, &Handle::number(x))
}

/// A value outside the format string: a string as it is, an object as node's inspector shows it
/// (`inspect`), a primitive as `push_primitive`.
fn push_value(cx: &mut Cx, b: &mut StrBuf, v: &Handle) -> Result<(), Throw> {
    push_inspected(cx, b, v, Options::DEFAULT)
}

/// `v` inspected with `opts`; a string as it is.
fn push_inspected(cx: &mut Cx, b: &mut StrBuf, v: &Handle, opts: Options) -> Result<(), Throw> {
    if !v.is_object() {
        return push_primitive(cx, b, v);
    }
    let s = inspect(cx, v, opts)?;
    b.push_str(&s);
    Ok(())
}

/// `%s` (node's `formatWithOptions`): a primitive as `push_primitive`, a function and an object
/// whose `toString` is its class's own as ToString gives it, any other object inspected one
/// level deep.
fn push_s(cx: &mut Cx, b: &mut StrBuf, v: &Handle) -> Result<(), Throw> {
    if !v.is_object() {
        return push_primitive(cx, b, v);
    }
    if v.is_callable() || !has_builtin_to_string(cx, v)? {
        return cx.append_string(b, v);
    }
    push_inspected(cx, b, v, Options { depth: 0, show_hidden: false })
}

/// A primitive: a string as it is, a number by `push_number`, a symbol as
/// `Symbol(description)`, a BigInt as its digits and `n` (node's inspector), anything else by
/// ToString.
fn push_primitive(cx: &mut Cx, b: &mut StrBuf, v: &Handle) -> Result<(), Throw> {
    if v.is_symbol() {
        let s = cx.symbol_string(v);
        return cx.append_string(b, &s);
    }
    if v.is_bigint() {
        cx.append_string(b, v)?;
        b.push_latin1(b"n");
        return Ok(());
    }
    match v.as_f64() {
        Some(x) => push_number(cx, b, x),
        None => cx.append_string(b, v),
    }
}

/// `%j`: node's `tryStringify`, `JSON.stringify(v)` (the engine's own, whatever a program did to
/// the global `JSON`): its text, `undefined` when it has none (a function, undefined), and
/// `[Circular]` for the TypeError of a cycle; any other error goes on to the caller.
fn push_json(cx: &mut Cx, b: &mut StrBuf, v: &Handle) -> Result<(), Throw> {
    match crate::json::stringify_value(cx, v) {
        Ok(Some(s)) => cx.append_string(b, &s),
        Ok(None) => {
            b.push_latin1(b"undefined");
            Ok(())
        }
        Err((t, true)) => {
            drop(cx.catch(t));
            b.push_latin1(b"[Circular]");
            Ok(())
        }
        Err((t, false)) => Err(t),
    }
}

/// node's `formatWithOptions` (lib/internal/util/inspect.js), step for step, as UTF-8 text (a
/// lone surrogate as U+FFFD, as `print` writes it).
fn format(cx: &mut Cx, args: Args) -> Result<String, Throw> {
    let mut b = StrBuf::default();
    let mut a = 0;
    let mut join = false;
    let first = args.get(0);
    if let Some(u) = first.as_units()
        && args.len() > 1
    {
        let mut last = 0;
        let mut i = 0;
        while i + 1 < u.len() {
            if u.at(i) == b'%' as u16 {
                i += 1;
                let next = u.at(i);
                if a + 1 != args.len() {
                    // Each placeholder takes the next argument; an unknown one stays as text.
                    let mut item = StrBuf::default();
                    match next {
                        0x73 /* s */ => {
                            a += 1;
                            push_s(cx, &mut item, args.get(a))?;
                        }
                        // A symbol has no number: node prints NaN for it rather than throw.
                        0x64 | 0x69 | 0x66 /* d i f */ if args.get(a + 1).is_symbol() => {
                            a += 1;
                            item.push_latin1(b"NaN");
                        }
                        // A BigInt as `%s` gives it (`%f` parses its text, below).
                        0x64 | 0x69 /* d i */ if args.get(a + 1).is_bigint() => {
                            a += 1;
                            push_primitive(cx, &mut item, args.get(a))?;
                        }
                        0x64 /* d */ => {
                            a += 1;
                            let x = cx.to_number(args.get(a))?;
                            push_number(cx, &mut item, x)?;
                        }
                        0x69 /* i */ => {
                            a += 1;
                            let s = cx.to_string(args.get(a))?;
                            push_number(cx, &mut item, parse_int_units(units(&s), 0))?;
                        }
                        0x66 /* f */ => {
                            a += 1;
                            let s = cx.to_string(args.get(a))?;
                            push_number(cx, &mut item, parse_float_units(units(&s)))?;
                        }
                        0x63 /* c */ => a += 1,
                        0x6a /* j */ => {
                            a += 1;
                            push_json(cx, &mut item, args.get(a))?;
                        }
                        0x4f /* O */ => {
                            a += 1;
                            push_value(cx, &mut item, args.get(a))?;
                        }
                        0x6f /* o */ => {
                            a += 1;
                            push_inspected(cx, &mut item, args.get(a), Options { depth: 4, show_hidden: true })?;
                        }
                        0x25 /* % */ => {
                            b.push_units(part(u, last, i));
                            last = i + 1;
                            i += 1;
                            continue;
                        }
                        _ => {
                            i += 1;
                            continue;
                        }
                    }
                    if last != i - 1 {
                        b.push_units(part(u, last, i - 1));
                    }
                    b.push_units(item.units());
                    last = i + 1;
                } else if next == b'%' as u16 {
                    b.push_units(part(u, last, i));
                    last = i + 1;
                }
            }
            i += 1;
        }
        if last != 0 {
            a += 1;
            join = true;
            if last < u.len() {
                b.push_units(part(u, last, u.len()));
            }
        }
    }
    while a < args.len() {
        if join {
            b.push_latin1(b" ");
        }
        push_value(cx, &mut b, args.get(a))?;
        join = true;
        a += 1;
    }
    let s = cx.string_from(&b)?;
    cx.to_rust_string(&s)
}
