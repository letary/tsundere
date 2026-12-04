//! What a host's reads and writes cost through each API: the Rust embedding API (`tsundere_vm`)
//! and the C API (`tsun_*`, called from Rust here as a C host calls them), each operation in ns,
//! the best of five rounds. `cargo run --release -p tsundere-capi --example embed_bench`.
//!
//! The two run one after the other (one VM at a time): the Rust engine first, then a VM of the
//! C API's own. The section on whole values made from a host's data runs the C API on the Rust
//! engine's VM (the `interop` door), in rounds interleaved with the Rust API's ways.

use std::hint::black_box;
use std::time::Instant;
use tsundere_capi::*;
use tsundere_vm::{BuildFailed, Builder, Context, Engine, Name, Persistent, TypedArrayKind, Value, Visit};

const ROUNDS: usize = 5;

/// The best time per run of each of `fs`, in ns: rounds that run every one `n` times in turn, so
/// that what else the machine does falls on all of them alike.
fn race(n: usize, fs: &mut [&mut dyn FnMut()]) -> Vec<f64> {
    let mut best = vec![f64::MAX; fs.len()];
    for _ in 0..ROUNDS + 2 {
        for (i, f) in fs.iter_mut().enumerate() {
            let t = Instant::now();
            for _ in 0..n {
                f();
            }
            best[i] = best[i].min(t.elapsed().as_nanos() as f64 / n as f64);
        }
    }
    best
}

/// The best time of `n` runs of `f`, per run, in ns.
fn time(n: usize, mut f: impl FnMut()) -> f64 {
    let mut best = f64::MAX;
    for _ in 0..ROUNDS {
        let t = Instant::now();
        for _ in 0..n {
            f();
        }
        best = best.min(t.elapsed().as_nanos() as f64 / n as f64);
    }
    best
}

fn row(what: &str, ns: f64) {
    println!("{what:<44} {ns:>9.1} ns");
}

const SETUP: &str = "globalThis.nums = Array.from({ length: 1000 }, (_, i) => i * 0.5);\
     globalThis.short = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];\
     globalThis.text = 'node-label-0123456789';\
     globalThis.wide = 'métro → ville ⟶ 0123';\
     globalThis.obj = { a: 1, b: 2, c: 3, d: 4, e: 5, f: 6, g: 7, x: 42 };\
     globalThis.add = (a, b) => a + b;\
     globalThis.record = { id: 12, name: 'node-label', tags: ['a', 'b', 'c'], pos: { x: 1.5, y: 2.5, z: 3 }, visible: true,\
       items: Array.from({ length: 20 }, (_, i) => ({ k: i, v: 'x' + i })) };\
     globalThis.jsonText = JSON.stringify(record);\
     globalThis.tick = (dt) => dt * 2;";

/// A host's form of a value: what the runtime's `readData` makes (its `LeValue`).
#[allow(dead_code)]
enum Data {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Data>),
    Obj(Vec<(String, Data)>),
}

/// `readData` as one-question calls of the Rust API: what each is, `keys`, a `get` and a text
/// per member.
fn read_calls<'e>(ctx: &Context<'e>, v: &Value<'e>) -> Data {
    if let Some(x) = v.as_number() {
        return Data::Num(x);
    }
    if let Some(b) = v.as_bool() {
        return Data::Bool(b);
    }
    if v.is_string() {
        return Data::Str(v.to_string(ctx).unwrap());
    }
    if !v.is_object() || v.is_function() {
        return Data::Null;
    }
    if v.is_array() {
        let n = v.get(ctx, "length").unwrap().as_number().unwrap() as u32;
        return Data::Arr((0..n).map(|i| read_calls(ctx, &v.get(ctx, i).unwrap())).collect());
    }
    let mut members = Vec::new();
    for k in v.keys(ctx) {
        let m = v.get(ctx, &k).unwrap();
        if m.is_undefined() || m.is_function() {
            continue;
        }
        members.push((k.to_string(ctx).unwrap(), read_calls(ctx, &m)));
    }
    Data::Obj(members)
}

/// The members of a value counted and their text measured, through one-question calls: the
/// crossing alone, nothing kept.
fn count_calls<'e>(ctx: &Context<'e>, v: &Value<'e>) -> usize {
    if let Some(n) = v.with_str(str::len) {
        return n;
    }
    if !v.is_object() || v.is_function() {
        return 1;
    }
    if let Some(n) = v.array_len() {
        return (0..n).map(|i| count_calls(ctx, &v.get(ctx, i).unwrap())).sum();
    }
    v.keys(ctx).iter().map(|k| k.with_str(str::len).unwrap_or(0) + count_calls(ctx, &v.get(ctx, k).unwrap())).sum()
}

/// The same through one walk.
fn count_walk<'e>(ctx: &Context<'e>, v: &Value<'e>) -> usize {
    let mut n = 0;
    v.walk(ctx, |x| -> Result<(), ()> {
        n += match x {
            Visit::String(s) | Visit::Key(s) => s.len(),
            Visit::Array(_) | Visit::Object | Visit::End => 0,
            _ => 1,
        };
        Ok(())
    })
    .unwrap();
    n
}

/// `readData` as one walk.
fn read_walk<'e>(ctx: &Context<'e>, v: &Value<'e>) -> Data {
    let mut stack: Vec<(Data, Option<String>)> = vec![(Data::Arr(Vec::new()), None)];
    let mut key: Option<String> = None;
    fn put(stack: &mut [(Data, Option<String>)], key: &mut Option<String>, d: Data) {
        match &mut stack.last_mut().unwrap().0 {
            Data::Arr(items) => items.push(d),
            Data::Obj(members) => members.push((key.take().unwrap_or_default(), d)),
            _ => unreachable!(),
        }
    }
    v.walk(ctx, |x| -> Result<(), ()> {
        match x {
            Visit::Number(n) => put(&mut stack, &mut key, Data::Num(n)),
            Visit::Bool(b) => put(&mut stack, &mut key, Data::Bool(b)),
            Visit::String(s) => put(&mut stack, &mut key, Data::Str(s.to_owned())),
            Visit::Array(n) => stack.push((Data::Arr(Vec::with_capacity(n as usize)), key.take())),
            Visit::Object => stack.push((Data::Obj(Vec::new()), key.take())),
            Visit::Key(k) => key = Some(k.to_owned()),
            Visit::End => {
                let (d, k) = stack.pop().unwrap();
                key = k;
                put(&mut stack, &mut key, d);
            }
            _ => put(&mut stack, &mut key, Data::Null),
        }
        Ok(())
    })
    .unwrap();
    match stack.pop() {
        Some((Data::Arr(mut v), _)) => v.pop().unwrap(),
        _ => unreachable!(),
    }
}

/// `readData` as the runtime's C++ arm makes it, through the C API.
unsafe fn read_c(ctx: *mut Context_, v: tsun_value) -> Data {
    unsafe {
        let text = |v: tsun_value| {
            let mut n = 0;
            let s = tsun_to_utf8(ctx, v, &mut n);
            let out = String::from_utf8_lossy(core::slice::from_raw_parts(s as *const u8, n)).into_owned();
            tsun_free_utf8(s, n);
            out
        };
        match tsun_type(v) {
            2 => return Data::Bool(v == 0xFFFC000000000003),
            3 => return Data::Num(tsun_number_of(v)),
            4 => return Data::Str(text(v)),
            6 => {}
            _ => return Data::Null,
        }
        let length = |o: tsun_value| {
            let l = tsun_get(ctx, o, c"length".as_ptr(), 6);
            let n = tsun_number_of(l) as u32;
            tsun_release(l);
            n
        };
        if tsun_is_array(v) == 1 {
            let n = length(v);
            return Data::Arr((0..n).map(|i| {
                let e = tsun_get_index(ctx, v, i);
                let d = read_c(ctx, e);
                tsun_release(e);
                d
            }).collect());
        }
        let names = tsun_keys(ctx, v);
        let mut members = Vec::new();
        for i in 0..length(names) {
            let name = tsun_get_index(ctx, names, i);
            let m = tsun_get_key(ctx, v, name);
            let t = tsun_type(m);
            if t != 0 && t != 7 {
                members.push((text(name), read_c(ctx, m)));
            }
            tsun_release(m);
            tsun_release(name);
        }
        tsun_release(names);
        Data::Obj(members)
    }
}

type Context_ = tsundere_capi::Context;

fn rust() {
    let engine = Engine::new().unwrap();
    let ctx = engine.context();
    ctx.eval(SETUP, "bench.js").unwrap();
    let g = ctx.global();
    let nums = g.get(&ctx, "nums").unwrap();
    let short = g.get(&ctx, "short").unwrap();
    let text = g.get(&ctx, "text").unwrap();
    let wide = g.get(&ctx, "wide").unwrap();
    let obj = g.get(&ctx, "obj").unwrap();
    let add = g.get(&ctx, "add").unwrap();
    println!("-- the Rust API");
    row("array length (get \"length\")", time(200_000, || {
        black_box(short.get(&ctx, "length").unwrap().as_number());
    }));
    row("element by index (get i), per element", time(200, || {
        for i in 0..1000u32 {
            black_box(nums.get(&ctx, i).unwrap().as_number());
        }
    }) / 1000.0);
    row("1000 numbers into a Vec (get + to_number)", time(200, || {
        let mut out = Vec::with_capacity(1000);
        for i in 0..1000u32 {
            out.push(nums.get(&ctx, i).unwrap().to_number(&ctx).unwrap());
        }
        black_box(out);
    }));
    row("ASCII string to Rust (to_string)", time(200_000, || {
        black_box(text.to_string(&ctx).unwrap());
    }));
    row("non-ASCII string to Rust (to_string)", time(200_000, || {
        black_box(wide.to_string(&ctx).unwrap());
    }));
    row("property by name (get \"x\")", time(200_000, || {
        black_box(obj.get(&ctx, "x").unwrap());
    }));
    row("property write by name (set \"x\")", time(200_000, || {
        obj.set(&ctx, "x", 7).unwrap();
    }));
    row("array of 16 numbers (array + 16 set)", time(50_000, || {
        let a = ctx.array();
        for i in 0..16u32 {
            a.set(&ctx, i, i as f64 * 1.5).unwrap();
        }
        black_box(a);
    }));
    row("object of 4 properties (object + 4 set)", time(50_000, || {
        let o = ctx.object();
        o.set(&ctx, "x", 1).unwrap();
        o.set(&ctx, "y", 2).unwrap();
        o.set(&ctx, "pointerId", 3).unwrap();
        o.set(&ctx, "pressed", true).unwrap();
        black_box(o);
    }));
    row("call a JS function of 2 arguments", time(200_000, || {
        black_box(add.call(&ctx, &Value::undefined(), &[1.into(), 2.into()]).unwrap());
    }));
    println!("-- the Rust API: lists, text and names read and made at once");
    row("array length (array_len)", time(200_000, || {
        black_box(short.array_len());
    }));
    row("1000 numbers into a Vec (read_numbers)", time(2_000, || {
        let mut out = vec![0.0; nums.array_len().unwrap_or(0) as usize];
        nums.read_numbers(&ctx, &mut out).unwrap();
        black_box(out);
    }));
    row("1000 elements as values (elements)", time(2_000, || {
        black_box(nums.elements(&ctx).unwrap());
    }));
    row("ASCII string lent (with_str)", time(200_000, || {
        black_box(text.with_str(|s| s.len()));
    }));
    row("non-ASCII string lent (with_str)", time(200_000, || {
        black_box(wide.with_str(|s| s.len()));
    }));
    let mut line = String::with_capacity(64);
    row("ASCII string appended to a String (with_str)", time(200_000, || {
        line.clear();
        text.with_str(|s| line.push_str(s));
        black_box(&line);
    }));
    let x = ctx.name("x");
    row("property by name (get Name)", time(200_000, || {
        black_box(obj.get(&ctx, x).unwrap());
    }));
    row("property write by name (set Name)", time(200_000, || {
        obj.set(&ctx, x, 7).unwrap();
    }));
    row("array of 16 numbers (array_of)", time(50_000, || {
        black_box(ctx.array_of((0..16).map(|i| i as f64 * 1.5)));
    }));
    let (y, id, pressed) = (ctx.name("y"), ctx.name("pointerId"), ctx.name("pressed"));
    row("object of 4 properties (object_of, Names)", time(50_000, || {
        black_box(ctx.object_of([(x, Value::from(1)), (y, 2.into()), (id, 3.into()), (pressed, true.into())]).unwrap());
    }));
    println!("-- the Rust API: whole values, callbacks, JSON, installing");
    let record = g.get(&ctx, "record").unwrap();
    row("a record read whole (one-question calls)", time(20_000, || {
        black_box(read_calls(&ctx, &record));
    }));
    row("a record read whole (walk)", time(20_000, || {
        black_box(read_walk(&ctx, &record));
    }));
    assert_eq!(count_calls(&ctx, &record), count_walk(&ctx, &record));
    row("a record crossed, nothing kept (one-question calls)", time(20_000, || {
        black_box(count_calls(&ctx, &record));
    }));
    row("a record crossed, nothing kept (walk)", time(20_000, || {
        black_box(count_walk(&ctx, &record));
    }));
    let tick = ctx.persist(&g.get(&ctx, "tick").unwrap());
    row("a kept callback called (get + call)", time(200_000, || {
        black_box(tick.get(&ctx).call(&ctx, &Value::undefined(), &[16.5.into()]).unwrap());
    }));
    row("a kept callback called (with + call)", time(200_000, || {
        black_box(tick.with(&ctx, |f| f.call(&ctx, &Value::undefined(), &[16.5.into()])).unwrap());
    }));
    let raw = ctx.persist(&add).into_raw(&ctx);
    row("a callback number taken back and kept again", time(200_000, || {
        let p = Persistent::from_raw(&ctx, raw).unwrap();
        black_box(p.into_raw(&ctx));
    }));
    let json_text = g.get(&ctx, "jsonText").unwrap().to_string(&ctx).unwrap();
    row("JSON.parse via the global (get, get, call)", time(20_000, || {
        let json = ctx.global().get(&ctx, "JSON").unwrap();
        let parse = json.get(&ctx, "parse").unwrap();
        black_box(parse.call(&ctx, &json, &[ctx.string(&json_text).unwrap()]).unwrap());
    }));
    row("JSON.parse (parse_json)", time(20_000, || {
        black_box(ctx.parse_json(&json_text).unwrap());
    }));
    row("JSON.stringify via the global, to text", time(20_000, || {
        let json = ctx.global().get(&ctx, "JSON").unwrap();
        let stringify = json.get(&ctx, "stringify").unwrap();
        black_box(stringify.call(&ctx, &json, &[record.clone()]).unwrap().to_string(&ctx).unwrap());
    }));
    row("JSON.stringify (to_json)", time(20_000, || {
        black_box(record.to_json(&ctx).unwrap());
    }));
    let target = ctx.object();
    let names: Vec<_> = (0..729).map(|i| (format!("fn{i}"), ctx.name(&format!("fn{i}")))).collect();
    row("729 native functions installed (function + set)", time(50, || {
        for (text, name) in &names {
            let f = ctx.function_untyped(text, 1, |_, _, args| Ok(args.first().cloned().unwrap_or_default()));
            target.set(&ctx, *name, f).unwrap();
        }
    }));
    making(&ctx);
}

// ---------------------------------------------------------------------------------------------
// Whole values made from a host's data: property by property, a container at a time, one build,
// and the C API's way (the C++ runtime's `toJS`), on one VM so that the rounds interleave.

/// A host's value to make into JS (the runtime's `LeValue`), its keys by number in a table.
enum Host {
    Null,
    Bool(bool),
    Int(i32),
    Num(f64),
    Str(String),
    Bytes(Vec<u8>),
    Arr(Vec<Host>),
    Obj(Vec<(usize, Host)>),
}

/// The host's form of a JS value (read with a walk), its keys numbered into `keys`.
fn host_of<'e>(ctx: &Context<'e>, v: &Value<'e>, keys: &mut Vec<String>) -> Host {
    let mut stack: Vec<(Host, usize)> = vec![(Host::Arr(Vec::new()), 0)];
    let mut key = 0;
    fn put(stack: &mut [(Host, usize)], key: usize, h: Host) {
        match &mut stack.last_mut().unwrap().0 {
            Host::Arr(items) => items.push(h),
            Host::Obj(members) => members.push((key, h)),
            _ => unreachable!(),
        }
    }
    v.walk(ctx, |x| -> Result<(), ()> {
        match x {
            Visit::Number(n) if n == n as i32 as f64 && !(n == 0.0 && n.is_sign_negative()) => put(&mut stack, key, Host::Int(n as i32)),
            Visit::Number(n) => put(&mut stack, key, Host::Num(n)),
            Visit::Bool(b) => put(&mut stack, key, Host::Bool(b)),
            Visit::String(s) => put(&mut stack, key, Host::Str(s.to_owned())),
            Visit::Bytes(_, b) => put(&mut stack, key, Host::Bytes(b.to_vec())),
            Visit::Array(n) => stack.push((Host::Arr(Vec::with_capacity(n as usize)), key)),
            Visit::Object => stack.push((Host::Obj(Vec::new()), key)),
            Visit::Key(k) => {
                key = keys.iter().position(|t| t == k).unwrap_or_else(|| {
                    keys.push(k.to_owned());
                    keys.len() - 1
                })
            }
            Visit::End => {
                let (h, k) = stack.pop().unwrap();
                put(&mut stack, k, h);
            }
            _ => put(&mut stack, key, Host::Null),
        }
        Ok(())
    })
    .unwrap();
    match stack.pop() {
        Some((Host::Arr(mut v), _)) => v.pop().unwrap(),
        _ => unreachable!(),
    }
}

/// The values in a host's value (containers and leaves).
fn count(h: &Host) -> usize {
    match h {
        Host::Arr(items) => 1 + items.iter().map(count).sum::<usize>(),
        Host::Obj(members) => 1 + members.iter().map(|(_, m)| count(m)).sum::<usize>(),
        _ => 1,
    }
}

/// A leaf as a value, through the Rust API's own calls.
fn leaf<'e>(ctx: &Context<'e>, h: &Host) -> Value<'e> {
    match h {
        Host::Null => Value::null(),
        Host::Bool(b) => (*b).into(),
        Host::Int(i) => (*i).into(),
        Host::Num(x) => (*x).into(),
        Host::Str(s) => ctx.string(s).unwrap(),
        Host::Bytes(b) => ctx.typed_array(TypedArrayKind::Uint8, b).unwrap(),
        Host::Arr(_) | Host::Obj(_) => unreachable!(),
    }
}

/// Made property by property: an empty object or array, then a `set` (by a `Name`, or an index)
/// per member or element.
fn make_set<'e>(ctx: &Context<'e>, h: &Host, names: &[Name]) -> Value<'e> {
    match h {
        Host::Arr(items) => {
            let a = ctx.array();
            for (i, item) in items.iter().enumerate() {
                a.set(ctx, i, make_set(ctx, item, names)).unwrap();
            }
            a
        }
        Host::Obj(members) => {
            let o = ctx.object();
            for (k, m) in members {
                o.set(ctx, names[*k], make_set(ctx, m, names)).unwrap();
            }
            o
        }
        _ => leaf(ctx, h),
    }
}

/// Made a container at a time (`array_of`, `object_of` with `Name`s).
fn make_of<'e>(ctx: &Context<'e>, h: &Host, names: &[Name]) -> Value<'e> {
    match h {
        Host::Arr(items) => ctx.array_of(items.iter().map(|item| make_of(ctx, item, names))),
        Host::Obj(members) => ctx.object_of(members.iter().map(|(k, m)| (names[*k], make_of(ctx, m, names)))).unwrap(),
        _ => leaf(ctx, h),
    }
}

/// The events of a host's value, to a builder (a recursive driver).
fn emit(b: &mut Builder<'_, '_>, h: &Host, names: &[Name]) -> Result<(), BuildFailed> {
    match h {
        Host::Null => b.null(),
        Host::Bool(x) => b.bool(*x),
        Host::Int(i) => b.int(*i),
        Host::Num(x) => b.number(*x),
        Host::Str(s) => b.string(s),
        Host::Bytes(bytes) => b.bytes(Some(TypedArrayKind::Uint8), bytes),
        Host::Arr(items) => {
            b.array(items.len() as u32)?;
            for item in items {
                emit(b, item, names)?;
            }
            b.end()
        }
        Host::Obj(members) => {
            b.object()?;
            for (k, m) in members {
                b.key(names[*k])?;
                emit(b, m, names)?;
            }
            b.end()
        }
    }
}

/// Made through the C API as the C++ runtime's `toJS` makes it: `tsun_object` and a `tsun_set`
/// by the key's text per member, `tsun_array` and `tsun_set_index` per element.
unsafe fn make_c(c: *mut Context_, h: &Host, keys: &[String]) -> tsun_value {
    unsafe {
        match h {
            Host::Null => TSUN_NULL_WORD,
            Host::Bool(b) => tsun_boolean(*b as i32),
            Host::Int(i) => tsun_number(*i as f64),
            Host::Num(x) => tsun_number(*x),
            Host::Str(s) => tsun_string(c, s.as_ptr() as *const _, s.len()),
            Host::Bytes(b) => tsun_typed_array(c, 1, b.as_ptr() as *const _, b.len()),
            Host::Arr(items) => {
                let a = tsun_array(c);
                for (i, item) in items.iter().enumerate() {
                    let v = make_c(c, item, keys);
                    tsun_set_index(c, a, i as u32, v);
                    tsun_release(v);
                }
                a
            }
            Host::Obj(members) => {
                let o = tsun_object(c);
                for (k, m) in members {
                    let v = make_c(c, m, keys);
                    let key = &keys[*k];
                    tsun_set(c, o, key.as_ptr() as *const _, key.len(), v);
                    tsun_release(v);
                }
                o
            }
        }
    }
}

const MAKE_SETUP: &str = "globalThis.flat4 = { x: 1, y: 2, pointerId: 3, pressed: true };\
     globalThis.flat12 = { id: 7, x: 1.5, y: -2.25, w: 100, h: 50, visible: true, name: 'node-12', kind: 'sprite', z: 3, alpha: 0.5, rot: 0, tag: 'a' };\
     globalThis.nums16 = Array.from({ length: 16 }, (_, i) => i * 1.5);\
     globalThis.list1000 = Array.from({ length: 1000 }, (_, i) => ({ id: i, x: i * 0.25 + 0.1, name: 'item-' + i, on: i % 3 == 0 }));\
     globalThis.texts = { title: 'A title of sixty characters, more or less, for the record.', author: 'Ana María López',\
       body: 'Lorem ipsum dolor sit amet — consectetur adipiscing elit, sed do eiusmod tempor. '.repeat(5),\
       tags: ['alpha', 'beta', 'gamma', 'delta', 'epsilon', 'zeta', 'eta', 'theta'],\
       meta: { a: 'Привет, мир, как дела?', b: 'twenty characters...', c: 'another short string', d: '東京都渋谷区', e: 'node-label-0123456789', f: 'x' } };\
     globalThis.bytes64 = new Uint8Array(64).map((_, i) => i);\
     globalThis.bytes4096 = new Uint8Array(4096).map((_, i) => i & 255);";

fn making(ctx: &Context<'_>) {
    ctx.eval(MAKE_SETUP, "make.js").unwrap();
    let g = ctx.global();
    let mut keys = Vec::new();
    let cases: Vec<(&str, Host, usize)> = [
        ("a flat object of 4 properties", "flat4", 20_000),
        ("a flat object of 12 properties", "flat12", 10_000),
        ("an array of 16 numbers", "nums16", 20_000),
        ("1,000 objects of one shape (4 properties)", "list1000", 40),
        ("a nested record (readData's)", "record", 2_000),
        ("a record of strings", "texts", 5_000),
        ("64 bytes (Uint8Array)", "bytes64", 50_000),
        ("4,096 bytes (Uint8Array)", "bytes4096", 20_000),
    ]
    .into_iter()
    .map(|(what, global, n)| (what, host_of(ctx, &g.get(ctx, global).unwrap(), &mut keys), n))
    .collect();
    let names: Vec<Name> = keys.iter().map(|k| ctx.name(k)).collect();
    let c = tsundere_vm::interop::c_context(ctx);
    println!("-- whole values made from a host's data: ns a value (whole), and per value in it");
    println!("{:<44} {:>6}   {:>9} {:>9} {:>9} {:>9}", "", "values", "set", "_of", "build", "C API");
    for (what, h, n) in &cases {
        // The four make the same value.
        let json = make_set(ctx, h, &names).to_json(ctx).unwrap();
        assert_eq!(make_of(ctx, h, &names).to_json(ctx).unwrap(), json);
        assert_eq!(ctx.build(|b| emit(b, h, &names)).unwrap().to_json(ctx).unwrap(), json);
        let made = unsafe { tsundere_vm::interop::from_word(ctx, make_c(c, h, &keys)) };
        assert_eq!(made.to_json(ctx).unwrap(), json);
        let t = race(
            *n,
            &mut [
                &mut || {
                    black_box(make_set(ctx, h, &names));
                },
                &mut || {
                    black_box(make_of(ctx, h, &names));
                },
                &mut || {
                    black_box(ctx.build(|b| emit(b, h, &names)).unwrap());
                },
                &mut || unsafe {
                    let v = make_c(c, h, &keys);
                    black_box(v);
                    tsun_release(v);
                },
            ],
        );
        let values = count(h);
        println!("{what:<44} {values:>6}   {:>9.0} {:>9.0} {:>9.0} {:>9.0}", t[0], t[1], t[2], t[3]);
        let per = |i: usize| t[i] / values as f64;
        println!("{:<44} {:>6}   {:>9.1} {:>9.1} {:>9.1} {:>9.1}", "  per value", "", per(0), per(1), per(2), per(3));
    }
}

fn c() {
    unsafe {
        let ctx = tsun_new();
        assert!(!ctx.is_null());
        let r = tsun_eval(ctx, SETUP.as_ptr() as *const _, SETUP.len(), c"bench.js".as_ptr());
        assert_ne!(r, TSUN_EXCEPTION_WORD);
        let g = tsun_global(ctx);
        let prop = |o: tsun_value, n: &str| tsun_get(ctx, o, n.as_ptr() as *const _, n.len());
        let nums = prop(g, "nums");
        let short = prop(g, "short");
        let text = prop(g, "text");
        let wide = prop(g, "wide");
        let obj = prop(g, "obj");
        let add = prop(g, "add");
        println!("-- the C API");
        row("array length (tsun_get \"length\")", time(200_000, || {
            let l = tsun_get(ctx, short, c"length".as_ptr(), 6);
            black_box(tsun_number_of(l));
            tsun_release(l);
        }));
        row("element by index (tsun_get_index), per element", time(200, || {
            for i in 0..1000u32 {
                let v = tsun_get_index(ctx, nums, i);
                black_box(tsun_number_of(v));
                tsun_release(v);
            }
        }) / 1000.0);
        row("1000 numbers into a Vec (get_index + to_number)", time(200, || {
            let mut out = Vec::with_capacity(1000);
            for i in 0..1000u32 {
                let v = tsun_get_index(ctx, nums, i);
                let mut x = 0.0;
                tsun_to_number(ctx, v, &mut x);
                tsun_release(v);
                out.push(x);
            }
            black_box(out);
        }));
        row("ASCII string to C (tsun_to_utf8 + free)", time(200_000, || {
            let mut n = 0;
            let s = tsun_to_utf8(ctx, text, &mut n);
            black_box(s);
            tsun_free_utf8(s, n);
        }));
        row("non-ASCII string to C (tsun_to_utf8 + free)", time(200_000, || {
            let mut n = 0;
            let s = tsun_to_utf8(ctx, wide, &mut n);
            black_box(s);
            tsun_free_utf8(s, n);
        }));
        row("property by name (tsun_get \"x\")", time(200_000, || {
            let v = tsun_get(ctx, obj, c"x".as_ptr(), 1);
            black_box(v);
            tsun_release(v);
        }));
        row("property write by name (tsun_set \"x\")", time(200_000, || {
            tsun_set(ctx, obj, c"x".as_ptr(), 1, tsun_number(7.0));
        }));
        row("array of 16 numbers (tsun_array + 16 set_index)", time(50_000, || {
            let a = tsun_array(ctx);
            for i in 0..16u32 {
                tsun_set_index(ctx, a, i, tsun_number(i as f64 * 1.5));
            }
            black_box(a);
            tsun_release(a);
        }));
        row("object of 4 properties (tsun_object + 4 set)", time(50_000, || {
            let o = tsun_object(ctx);
            tsun_set(ctx, o, c"x".as_ptr(), 1, tsun_number(1.0));
            tsun_set(ctx, o, c"y".as_ptr(), 1, tsun_number(2.0));
            tsun_set(ctx, o, c"pointerId".as_ptr(), 9, tsun_number(3.0));
            tsun_set(ctx, o, c"pressed".as_ptr(), 7, tsun_boolean(1));
            black_box(o);
            tsun_release(o);
        }));
        row("call a JS function of 2 arguments (tsun_call)", time(200_000, || {
            let args = [tsun_number(1.0), tsun_number(2.0)];
            let v = tsun_call(ctx, add, TSUN_UNDEFINED_WORD, 2, args.as_ptr());
            black_box(v);
            tsun_release(v);
        }));
        let record = prop(g, "record");
        row("a record read whole (readData through the C API)", time(20_000, || {
            black_box(read_c(ctx, record));
        }));
        tsun_release(record);
        println!("-- the C API: names interned once");
        let x = tsun_intern(ctx, c"x".as_ptr(), 1);
        row("property by name (tsun_get_atom)", time(200_000, || {
            let v = tsun_get_atom(ctx, obj, x);
            black_box(v);
            tsun_release(v);
        }));
        row("property write by name (tsun_set_atom)", time(200_000, || {
            tsun_set_atom(ctx, obj, x, tsun_number(7.0));
        }));
        for v in [g, nums, short, text, wide, obj, add] {
            tsun_release(v);
        }
        tsun_free(ctx);
    }
}

/// The header's constants (`TSUN_EXCEPTION`, `TSUN_UNDEFINED`, `TSUN_NULL`), as words.
const TSUN_EXCEPTION_WORD: tsun_value = 0xFFFC000000000100;
const TSUN_UNDEFINED_WORD: tsun_value = 0xFFFC000000000000;
const TSUN_NULL_WORD: tsun_value = 0xFFFC000000000001;

fn main() {
    rust();
    c();
}
