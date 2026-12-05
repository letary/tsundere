//! What a native function's call from JS costs, by the way it is declared: an untyped one that
//! decodes its arguments by hand (the generated bridges of a host this API grew from), the typed
//! forms of the same, a view of a typed array and a copy of one, a plain array in and out, a
//! 3-vector in each shape a typed function returns one, an object built while a view is lent, a
//! kept callback called by the host, and the C API's function as the control.
//!
//! `cargo run --release -p tsundere-capi --example native_calls` prints ns per call (the best of
//! rounds that run every kind in turn); with `--features dere` the JS loops are compiled. With
//! arguments, `native_calls <kind> <n>` makes `n` calls of one kind once, for a counter of
//! instructions (`perf stat`, the difference of `n` and 0 over `n`).

use std::hint::black_box;
use std::sync::OnceLock;
use std::time::Instant;
use tsundere_capi::*;
use tsundere_vm::{Callback, Context, Engine, Exception, FunctionOptions, List, Name, Struct, Value};

/// The loops, typed so that the JIT compiles them (`--features dere`). Each reads its function
/// into a local first: a host's global read by name each time would be half of what is counted.
const LOOPS: &str = "
function loop_none(n: i32): void { let s: i32 = 0; for (let i: i32 = 0; i < n; i++) s = i32(s + i); }
function loop_js(n: i32): void { const f = jsSet4; for (let i: i32 = 0; i < n; i++) f(i, 1.5, 2.5, 3.5); }
function loop_set4(n: i32): void { const f = set4; for (let i: i32 = 0; i < n; i++) f(i, 1.5, 2.5, 3.5); }
function loop_view(n: i32): void { const f = sumv; const v = new Float32Array([1, 2, 3, 4]); for (let i: i32 = 0; i < n; i++) f(v); }
function loop_vec(n: i32): void { const f = vec3; for (let i: i32 = 0; i < n; i++) f(i); }
function loop_into(n: i32): void { const f = into3; const out = new Float32Array(3); for (let i: i32 = 0; i < n; i++) f(i, out); }
function loop_list(n: i32): void { const f = suml; const a = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]; for (let i: i32 = 0; i < n; i++) f(a); }
function loop_stats(n: i32): void { const f = stats3; const v = new Float32Array([1, 2, 3]); for (let i: i32 = 0; i < n; i++) f(v); }
class Vec3 implements Struct {
  x: f64; y: f64; z: f64;
  constructor(x: number, y: number, z: number) { this.x = x; this.y = y; this.z = z }
}
// A typed function is called by name only: the host calls these.
globalThis.loop_none = (n) => loop_none(i32(n));
globalThis.loop_js = (n) => loop_js(i32(n));
globalThis.loop_set4 = (n) => loop_set4(i32(n));
globalThis.loop_view = (n) => loop_view(i32(n));
globalThis.loop_vec = (n) => loop_vec(i32(n));
globalThis.loop_into = (n) => loop_into(i32(n));
globalThis.loop_list = (n) => loop_list(i32(n));
globalThis.loop_stats = (n) => loop_stats(i32(n));
globalThis.Vec3 = Vec3;
globalThis.jsSet4 = (id, x, y, z) => {};
globalThis.tick = (dt) => dt * 2;
";

#[derive(Clone, Copy)]
struct V3 {
    x: f32,
    y: f32,
    z: f32,
}

impl Struct for V3 {
    const NAME: &'static str = "Vec3";
    const FIELDS: &'static [&'static str] = &["x", "y", "z"];
    fn from_fields(f: &[f64]) -> V3 {
        V3 { x: f[0] as f32, y: f[1] as f32, z: f[2] as f32 }
    }
    fn to_fields(&self, f: &mut [f64]) {
        f.copy_from_slice(&[self.x as f64, self.y as f64, self.z as f64]);
    }
}

// The bridges' hand decoding (runtime/rust/src/js.rs of the host), as their generator prints it.
#[inline]
fn f64_at<'a>(ctx: &Context<'a>, a: &[Value<'a>], i: usize) -> f64 {
    match a.get(i) {
        None => 0.0,
        Some(v) => match v.as_number() {
            Some(x) => x,
            None => v.to_number(ctx).unwrap_or(0.0),
        },
    }
}

#[inline]
fn to_u32(d: f64) -> u32 {
    let u = d as u32;
    if u as f64 == d {
        return u;
    }
    if !d.is_finite() {
        return 0;
    }
    let mut m = d.trunc() % 4294967296.0;
    if m < 0.0 {
        m += 4294967296.0;
    }
    m as u32
}

/// The engine function every 4-number kind ends in.
#[inline(never)]
fn engine_set(id: u32, x: f32, y: f32, z: f32) {
    black_box((id, x, y, z));
}

/// The 3-vector every vector kind returns.
#[inline(never)]
fn engine_get(id: u32) -> [f32; 3] {
    black_box([id as f32, 2.0, 3.0])
}

/// The names of a 3-vector's object, interned once.
fn xyz(ctx: &Context<'_>) -> [Name; 3] {
    static NAMES: OnceLock<[Name; 3]> = OnceLock::new();
    *NAMES.get_or_init(|| [ctx.name("x"), ctx.name("y"), ctx.name("z")])
}

/// An object of a lent view's first three numbers, built while the view is out: property by
/// property.
fn stats_define<'e>(ctx: &Context<'e>, v: &[f32]) -> Result<Value<'e>, Exception<'e>> {
    let [x, y, z] = xyz(ctx);
    let o = ctx.object();
    o.define(ctx, x, v[0] as f64)?;
    o.define(ctx, y, v[1] as f64)?;
    o.define(ctx, z, v[2] as f64)?;
    Ok(o)
}

/// The same object made at once.
fn stats_object_of<'e>(ctx: &Context<'e>, v: &[f32]) -> Result<Value<'e>, Exception<'e>> {
    let [x, y, z] = xyz(ctx);
    ctx.object_of([(x, v[0] as f64), (y, v[1] as f64), (z, v[2] as f64)])
}

/// The kinds of the Rust API: the global function each loop calls, and the loop.
const KINDS: &[(&str, &str)] = &[
    ("loop", "loop_none"),
    ("js", "loop_js"),
    ("untyped4", "loop_set4"),
    ("typed4", "loop_set4"),
    ("typed4-leaf", "loop_set4"),
    ("view", "loop_view"),
    ("vec-in", "loop_view"),
    ("list-in", "loop_list"),
    ("out-untyped", "loop_vec"),
    ("out-f32x3", "loop_vec"),
    ("out-tuple", "loop_vec"),
    ("out-object", "loop_vec"),
    ("out-struct", "loop_vec"),
    ("list-out", "loop_vec"),
    ("into", "loop_into"),
    ("define-lent", "loop_stats"),
    ("objectof-lent", "loop_stats"),
];

/// Puts the kind's functions on the global object.
fn install(ctx: &Context<'_>, kind: &str) {
    let g = ctx.global();
    let set = |name: &str, f: Value<'_>| g.set(ctx, name, f).unwrap();
    match kind {
        "untyped4" => set(
            "set4",
            ctx.function_untyped("set4", 4, |ctx, _, a| {
                if a.len() < 4 {
                    return Ok(Value::undefined());
                }
                engine_set(to_u32(f64_at(ctx, a, 0)), f64_at(ctx, a, 1) as f32, f64_at(ctx, a, 2) as f32, f64_at(ctx, a, 3) as f32);
                Ok(Value::undefined())
            }),
        ),
        "typed4" => set("set4", ctx.function("set4", |id: u32, x: f32, y: f32, z: f32| engine_set(id, x, y, z))),
        "typed4-leaf" => set("set4", ctx.function_with("set4", FunctionOptions::new().leaf(), |id: u32, x: f32, y: f32, z: f32| engine_set(id, x, y, z))),
        "view" => set("sumv", ctx.function("sumv", |v: &[f32]| v.iter().sum::<f32>())),
        "vec-in" => set("sumv", ctx.function("sumv", |v: Vec<f32>| v.iter().sum::<f32>())),
        "list-in" => set("suml", ctx.function("suml", |v: List<f64>| v.iter().sum::<f64>())),
        "list-out" => set("vec3", ctx.function("vec3", |id: u32| (0..16).map(|k| (id + k) as f64).collect::<List<f64>>())),
        "define-lent" => set("stats3", ctx.function("stats3", stats_define)),
        "objectof-lent" => set("stats3", ctx.function("stats3", stats_object_of)),
        "out-untyped" => set(
            "vec3",
            ctx.function_untyped("vec3", 1, |ctx, _, a| {
                if a.is_empty() {
                    return Ok(Value::undefined());
                }
                let out = engine_get(to_u32(f64_at(ctx, a, 0)));
                // SAFETY: floats read as their bytes.
                let bytes = unsafe { core::slice::from_raw_parts(out.as_ptr() as *const u8, 12) };
                Ok(ctx.typed_array(tsundere_vm::TypedArrayKind::Float32, bytes).unwrap_or_default())
            }),
        ),
        "out-f32x3" => set("vec3", ctx.function("vec3", |id: u32| engine_get(id))),
        "out-tuple" => set(
            "vec3",
            ctx.function("vec3", |id: u32| {
                let [x, y, z] = engine_get(id);
                (x, y, z)
            }),
        ),
        "out-object" | "out-struct" => {
            if kind == "out-struct" {
                ctx.struct_class::<V3>(&g.get(ctx, "Vec3").unwrap()).unwrap();
            }
            set(
                "vec3",
                ctx.function("vec3", |id: u32| {
                    let [x, y, z] = engine_get(id);
                    V3 { x, y, z }
                }),
            )
        }
        "into" => set(
            "into3",
            ctx.function("into3", |id: u32, out: &mut [f32]| {
                let v = engine_get(id);
                let n = out.len().min(3);
                out[..n].copy_from_slice(&v[..n]);
            }),
        ),
        _ => {}
    }
}

/// The best time per call of each kind, in ns: rounds that run every kind in turn.
fn rust_table(n: i32, rounds: usize) {
    let engine = Engine::new().unwrap();
    let ctxs: Vec<_> = KINDS
        .iter()
        .map(|(kind, _)| {
            let ctx = engine.context();
            ctx.eval(LOOPS, "loops.ts").unwrap();
            install(&ctx, kind);
            ctx
        })
        .collect();
    let mut best = vec![f64::MAX; KINDS.len()];
    for _ in 0..rounds {
        for (i, (_, run)) in KINDS.iter().enumerate() {
            let ctx = &ctxs[i];
            let f = ctx.global().get(ctx, *run).unwrap();
            let t = Instant::now();
            f.call(ctx, &Value::undefined(), &[Value::from(n)]).unwrap();
            best[i] = best[i].min(t.elapsed().as_nanos() as f64 / n as f64);
        }
    }
    for (i, (kind, _)) in KINDS.iter().enumerate() {
        println!("{kind:<16} {:>7.2} ns", best[i]);
    }
    // The host's calls of a kept callback.
    let ctx = &ctxs[0];
    let tick = ctx.global().get(ctx, "tick").unwrap();
    let cb: Callback<(f64,), f64> = Callback::new(ctx, &tick).unwrap();
    let kept = ctx.persist(&tick);
    let calls = n.max(1) as usize / 10;
    let (mut a, mut b) = (f64::MAX, f64::MAX);
    for _ in 0..rounds {
        let t = Instant::now();
        for _ in 0..calls {
            black_box(cb.call(ctx, (16.5,)).ok());
        }
        a = a.min(t.elapsed().as_nanos() as f64 / calls as f64);
        let t = Instant::now();
        for _ in 0..calls {
            black_box(kept.with(ctx, |f| f.call(ctx, &Value::undefined(), &[16.5.into()]).ok().and_then(|v| v.as_number())));
        }
        b = b.min(t.elapsed().as_nanos() as f64 / calls as f64);
    }
    println!("{:<16} {a:>7.2} ns", "callback");
    println!("{:<16} {b:>7.2} ns", "persistent+call");
    drop(cb);
    drop(kept);
}

/// One kind, `n` calls once (for a counter of instructions).
fn rust_once(kind: &str, n: i32) {
    let engine = Engine::new().unwrap();
    let ctx = engine.context();
    ctx.eval(LOOPS, "loops.ts").unwrap();
    if kind == "callback" || kind == "persistent" {
        let tick = ctx.global().get(&ctx, "tick").unwrap();
        let cb: Callback<(f64,), f64> = Callback::new(&ctx, &tick).unwrap();
        let kept = ctx.persist(&tick);
        for _ in 0..n {
            if kind == "callback" {
                black_box(cb.call(&ctx, (16.5,)).ok());
            } else {
                black_box(kept.with(&ctx, |f| f.call(&ctx, &Value::undefined(), &[16.5.into()]).ok().and_then(|v| v.as_number())));
            }
        }
        return;
    }
    install(&ctx, kind);
    let run = KINDS.iter().find(|(k, _)| *k == kind).map(|(_, r)| *r).expect("a kind");
    let f = ctx.global().get(&ctx, run).unwrap();
    f.call(&ctx, &Value::undefined(), &[Value::from(n)]).unwrap();
}

// ---------------------------------------------------------------------------------------------
// The C API's function as the control: the same four numbers decoded through `tsun_*`.

const TSUN_UNDEFINED: tsun_value = 0xFFFC000000000000;
const TSUN_EXCEPTION: tsun_value = 0xFFFC000000000100;

unsafe extern "C" fn c_set4(context: *mut core::ffi::c_void, _data: *mut core::ffi::c_void, _magic: i32, _this: u64, argc: i32, argv: *const u64) -> u64 {
    let ctx = context as *mut tsundere_capi::Context;
    if argc < 4 {
        return TSUN_UNDEFINED;
    }
    // SAFETY: the VM's arguments, `argc` of them.
    let a = unsafe { core::slice::from_raw_parts(argv, argc as usize) };
    let num = |v: u64| {
        // SAFETY: a live argument.
        let x = unsafe { tsun_number_of(v) };
        if !x.is_nan() {
            return x;
        }
        let mut r = 0.0;
        // SAFETY: as above.
        unsafe { tsun_to_number(ctx, v, &mut r) };
        r
    };
    engine_set(to_u32(num(a[0])), num(a[1]) as f32, num(a[2]) as f32, num(a[3]) as f32);
    TSUN_UNDEFINED
}

unsafe fn c_setup() -> (*mut tsundere_capi::Context, tsun_value) {
    unsafe {
        let ctx = tsun_new();
        assert!(!ctx.is_null());
        let r = tsun_eval(ctx, LOOPS.as_ptr() as *const _, LOOPS.len(), c"loops.ts".as_ptr());
        assert_ne!(r, TSUN_EXCEPTION);
        tsun_release(r);
        let f = tsun_function(ctx, c"set4".as_ptr(), 4, c_set4, core::ptr::null_mut(), 0, None);
        let g = tsun_global(ctx);
        tsun_set(ctx, g, c"set4".as_ptr(), 4, f);
        tsun_release(f);
        let run = tsun_get(ctx, g, c"loop_set4".as_ptr(), 9);
        tsun_release(g);
        (ctx, run)
    }
}

unsafe fn c_call(ctx: *mut tsundere_capi::Context, run: tsun_value, n: i32) {
    unsafe {
        let arg = tsun_number(n as f64);
        let r = tsun_call(ctx, run, TSUN_UNDEFINED, 1, &arg);
        assert_ne!(r, TSUN_EXCEPTION);
        tsun_release(r);
    }
}

fn c_table(n: i32, rounds: usize) {
    unsafe {
        let (ctx, run) = c_setup();
        let mut best = f64::MAX;
        for _ in 0..rounds {
            let t = Instant::now();
            c_call(ctx, run, n);
            best = best.min(t.elapsed().as_nanos() as f64 / n as f64);
        }
        println!("{:<16} {best:>7.2} ns", "capi4");
        tsun_release(run);
        tsun_free(ctx);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 3 {
        let n: i32 = args[2].parse().unwrap();
        if args[1] == "capi4" {
            unsafe {
                let (ctx, run) = c_setup();
                c_call(ctx, run, n);
                tsun_release(run);
                tsun_free(ctx);
            }
        } else {
            rust_once(&args[1], n);
        }
        return;
    }
    let rounds = 7;
    rust_table(2_000_000, rounds);
    c_table(2_000_000, rounds);
}
