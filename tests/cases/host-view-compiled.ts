// @env: TSUN_HOST=1
// @jit: mats, pairs, kinds, alternate, guarded, callback
// Typed host functions of views (tsun-dev's `host`, TSUN_HOST=1) called from compiled code, which
// calls their fast entries itself on arguments lent above its registers: a matrix read into an
// array kept across the loop (a 3D host's transform read), into parts of one buffer; two views,
// read and written, and the same buffer twice (refused); every element type; arguments that are
// no view of the parameter's kind (the ordinary call's TypeError, caught in compiled code); a
// site whose callee changes between functions of views, of numbers and JS functions; a function
// that is no leaf, given no view, whose callback calls functions of views from compiled code.
// Under node (--bless) `host` is a model of the same functions in JS: the expected output.
const host = (globalThis as any).host ?? model();
function model() {
  // A value as the ordinary call's messages name it.
  const kindWord = (v) => {
    if (v === undefined) return "undefined";
    if (v === null) return "null";
    switch (typeof v) {
      case "boolean": return "a boolean";
      case "number": return "a number";
      case "string": return "a string";
      case "symbol": return "a symbol";
      case "bigint": return "a BigInt";
      case "function": return "a function";
    }
    if (Array.isArray(v)) return "an array";
    if (ArrayBuffer.isView(v) && !(v instanceof DataView)) {
      const n = v[Symbol.toStringTag];
      return (n[0] === "I" ? "an " : "a ") + n;
    }
    if (v instanceof ArrayBuffer) return "an ArrayBuffer";
    return "an object";
  };
  const num = (name, v, i) => {
    if (typeof v === "symbol" || typeof v === "bigint") throw new TypeError(`${name}: argument ${i} is ${kindWord(v)}, not a number`);
    return +v;
  };
  const need = (name, n, a) => {
    if (a.length < n) throw new TypeError(`${name}: ${n} argument${n === 1 ? "" : "s"} required, ${a.length} passed`);
  };
  // A view parameter of elements `T` (a `Uint8Array`'s also takes a `Uint8ClampedArray` and an
  // ArrayBuffer's bytes); `opt`: null and undefined are no view.
  const view = (name, T, v, i, opt) => {
    if (opt && (v === undefined || v === null)) return null;
    if (v instanceof T) return v;
    if (T === Uint8Array && v instanceof Uint8ClampedArray) return v;
    if (T === Uint8Array && v instanceof ArrayBuffer) return new Uint8Array(v);
    const what = T === Uint8Array ? "a Uint8Array (or a Uint8ClampedArray, an ArrayBuffer)" : (T.name[0] === "I" ? "an " : "a ") + T.name;
    throw new TypeError(`${name}: argument ${i} is ${kindWord(v)}, not ${what}`);
  };
  // The views of one call, in order ([view, place, written]): two of one buffer (all of its bytes,
  // an empty one shares none), one of them written, are refused at the later one.
  const lend = (name, views) => {
    for (let j = 0; j < views.length; j++)
      for (let i = 0; i < j; i++) {
        const [a, , wa] = views[i];
        const [b, k, wb] = views[j];
        if (a && b && (wa || wb) && a.buffer === b.buffer && a.buffer.byteLength > 0)
          throw new TypeError(`${name}: argument ${k} views a buffer another argument views, and one of the two is written`);
      }
  };
  const host = {};
  const kinds = { i8: Int8Array, u8: Uint8Array, i16: Int16Array, u16: Uint16Array, i32: Int32Array, u32: Uint32Array, f32: Float32Array, f64: Float64Array, i64: BigInt64Array, u64: BigUint64Array };
  for (const [t, T] of Object.entries(kinds)) {
    host["at_" + t] = (...a) => {
      need("at_" + t, 2, a);
      const xs = view("at_" + t, T, a[0], 1);
      const i = num("at_" + t, a[1], 2) >>> 0;
      return i < xs.length ? Number(xs[i]) : null;
    };
    host["rev_" + t] = (...a) => {
      need("rev_" + t, 1, a);
      const xs = view("rev_" + t, T, a[0], 1);
      xs.reverse();
      return xs.length;
    };
  }
  host.optLen = (...a) => {
    const xs = view("optLen", Float32Array, a[0], 1, true);
    return xs ? xs.length : -1;
  };
  host.optFill = (...a) => {
    need("optFill", 2, a);
    const xs = view("optFill", Float64Array, a[0], 1, true);
    const x = num("optFill", a[1], 2);
    if (!xs) return -1;
    xs.fill(x);
    return xs.length;
  };
  host.optNums = (...a) => {
    const nil = (v) => v === undefined || v === null;
    const x = nil(a[0]) ? null : num("optNums", a[0], 1);
    const y = nil(a[1]) ? null : num("optNums", a[1], 2) >>> 0;
    const b = nil(a[2]) ? null : !!a[2];
    return [x, y, b];
  };
  host.copy = (...a) => {
    need("copy", 2, a);
    const dst = view("copy", Float32Array, a[0], 1);
    const src = view("copy", Float32Array, a[1], 2);
    lend("copy", [[dst, 1, true], [src, 2, false]]);
    const n = Math.min(dst.length, src.length);
    dst.set(src.subarray(0, n));
    return n;
  };
  host.dot = (...a) => {
    need("dot", 2, a);
    const x = view("dot", Float64Array, a[0], 1);
    const y = view("dot", Float64Array, a[1], 2);
    let s = 0;
    for (let i = 0; i < Math.min(x.length, y.length); i++) s += x[i] * y[i];
    return s;
  };
  host.madd = (...a) => {
    need("madd", 3, a);
    const k = Math.fround(num("madd", a[0], 1));
    const x = view("madd", Float32Array, a[1], 2);
    const out = view("madd", Float32Array, a[2], 3);
    lend("madd", [[x, 2, false], [out, 3, true]]);
    const n = Math.min(x.length, out.length);
    for (let i = 0; i < n; i++) out[i] = Math.fround(out[i] + Math.fround(k * x[i]));
    return n;
  };
  host.getMatrix = (...a) => {
    need("getMatrix", 2, a);
    const id = num("getMatrix", a[0], 1) >>> 0;
    const out = view("getMatrix", Float32Array, a[1], 2);
    for (let i = 0; i < Math.min(16, out.length); i++) out[i] = Math.fround(id * 100 + i);
  };
  host.checked = (...a) => {
    need("checked", 1, a);
    const xs = view("checked", Float32Array, a[0], 1);
    for (let i = 0; i < xs.length; i++) xs[i] += 1;
    if (xs.length > 2) throw new RangeError(`too long: ${xs.length}`);
    return xs.length;
  };
  host.viewCall = (...a) => {
    need("viewCall", 1, a);
    const x = num("viewCall", a[0], 1);
    const xs = view("viewCall", Float32Array, a[1], 2, true);
    if (xs) {
      if (xs.length) xs[0] = x;
      return x;
    }
    return +globalThis.handler(x);
  };
  host.viewThen = (...a) => {
    need("viewThen", 1, a);
    const xs = view("viewThen", Float32Array, a[0], 1);
    for (let i = 0; i < xs.length; i++) xs[i] += 1;
    try {
      return globalThis.handler(xs.length);
    } catch {
      return undefined;
    }
  };
  host.leafSum = (...a) => {
    need("leafSum", 1, a);
    const xs = view("leafSum", Float32Array, a[0], 1);
    let s = 0;
    for (const x of xs) s += x;
    return s;
  };
  host.ascii = (...a) => {
    need("ascii", 1, a);
    const b = view("ascii", Uint8Array, a[0], 1);
    try {
      return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(b);
    } catch {
      return "?";
    }
  };
  host.matE = (...a) => {
    if (a.length < 2) return 0;
    const id = num("matE", a[0], 1) >>> 0;
    const out = view("matE", Float32Array, a[1], 2);
    out.fill(id);
    return out.length;
  };
  host.mul = (...a) => {
    need("mul", 2, a);
    const x = num("mul", a[0], 1);
    return x * num("mul", a[1], 2);
  };
  return host;
}
const list = (a: any) => Array.from(a, String).join(",");
// A matrix read every turn into one array, and into parts of one buffer.
function mats(n: i32): f64 {
  const m = new Float32Array(16);
  const big = new Float32Array(64);
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    host.getMatrix(i, m);
    host.getMatrix(i + 1, big.subarray((i & 3) * 16, (i & 3) * 16 + 16));
    s = s + f64(m[0]) + f64(m[15]) + f64(big[(i & 3) * 16 + 15]);
  }
  return s;
}
print(mats(40), mats(0));
// Two views: of two buffers, read and written; of one buffer read twice; the same buffer written
// and read, refused (caught here, the loop goes on).
function pairs(n: i32): string {
  const a = new Float32Array([1, 2, 3, 4]);
  const b = new Float32Array(4);
  const d = new Float64Array([0.5, 1.5]);
  let out = "";
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    s = s + f64(host.madd(0.5, a, b)) + f64(host.dot(d, d)) + f64(host.copy(b.subarray(0, 2), a.subarray(2)));
    try {
      host.copy(a, a.subarray(i & 3));
    } catch (e: any) {
      if (i === 0) out += e.message + " ";
    }
  }
  return out + s + " " + list(b);
}
print(pairs(20));
// Every element type, read and written; refused for another kind.
const names = ["i8", "u8", "i16", "u16", "i32", "u32", "f32", "f64", "i64", "u64"];
const ats = names.map((t) => host["at_" + t]);
const revs = names.map((t) => host["rev_" + t]);
const arrays = [new Int8Array([1, -2]), new Uint8Array([3, 4]), new Int16Array([-5, 6]), new Uint16Array([7, 8]), new Int32Array([-9, 10]), new Uint32Array([11, 12]), new Float32Array([0.5, 13]), new Float64Array([0.25, 14]), new BigInt64Array([-15n, 16n]), new BigUint64Array([17n, 18n])];
function kinds(n: i32): string {
  let s: f64 = 0;
  let wrong: i32 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const k: i32 = i32(i % 10);
    const a = arrays[k];
    const at = ats[k];
    const rev = revs[k];
    s = s * 0.5 + f64(at(a, i & 1)) + f64(rev(a));
    try {
      ats[(k + 1) % 10](a, 0);
    } catch (e: any) {
      wrong = i32(wrong + 1);
    }
  }
  return s + " " + wrong + " " + arrays.map(list).join(";");
}
print(kinds(30));
// One site, the callee changing: functions of views, of numbers, a JS function.
function plus(a: any, b: any) {
  return String(a) + "+" + String(b);
}
function alternate(n: i32): string {
  const v = new Float32Array([1, 2]);
  const fs = [host.rev_f32, host.mul, plus, host.at_f32, host.optLen, host.getMatrix];
  let out = "";
  for (let i: i32 = 0; i < n; i++) {
    const f = fs[i % 6];
    try {
      out += String(f(v, i)) + ",";
    } catch (e: any) {
      out += e.name + ",";
    }
  }
  return out + list(v);
}
print(alternate(18));
// Arguments of other kinds at a site that took views: the ordinary call's refusals.
function guarded(n: i32): string {
  const vals = [new Float32Array(2), new Float64Array(2), [1, 2], null, new ArrayBuffer(8), new Float32Array(20).subarray(2, 18)];
  let out = "";
  for (let i: i32 = 0; i < n; i++) {
    try {
      host.getMatrix(i, vals[i % 6]);
      out += "ok ";
    } catch (e: any) {
      out += e.message.slice(0, 32) + " ";
    }
  }
  return out;
}
print(guarded(12));
// No leaf, given no view: its callback calls functions of views from compiled code.
(globalThis as any).handler = (x: number): number => inner(f64(x));
function inner(x: f64): f64 {
  const v = new Float32Array(16);
  host.getMatrix(x, v);
  return f64(v[15]) + f64(host.leafSum(v));
}
function callback(n: i32): f64 {
  let s: f64 = 0;
  const w = new Float32Array(1);
  for (let i: i32 = 0; i < n; i++) s = s + f64(host.viewCall(i, i % 2 ? null : w)) + f64(w[0]);
  return s;
}
print(callback(10));
