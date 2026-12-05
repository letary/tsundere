// @env: TSUN_HOST=1
// Typed host functions whose parameters are views of typed arrays (tsun-dev's `host`,
// TSUN_HOST=1), at sites the interpreter has made `CallH`: the fast entry takes a typed array of
// the parameter's element type, lends it as the ordinary call does, and leaves anything else to
// the ordinary call, with its messages. Every element type, read (`at_<t>`) and written
// (`rev_<t>`); a Uint8Array's also a Uint8ClampedArray and an ArrayBuffer; parts of buffers
// (subarrays, views at an offset), empty ones; optional views and numbers; two views of one
// buffer, one written (refused) or both read; a view of a buffer made with `maxByteLength`
// (here never resizable: a fixed view; in node a length-tracking one, not resized here). Each
// call is made twice from its site, so both paths print. Under node (--bless) `host` is a model of
// the same functions in JS (the typed functions' table, tsundere-vm's `typed.rs`): the expected
// output.
const host = globalThis.host ?? model();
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
const show = (f) => {
  try {
    return String(f());
  } catch (e) {
    return `${e.name}: ${e.message}`;
  }
};
const twice = (f) => {
  for (let k = 0; k < 2; k++) print(show(f));
};
const list = (a) => Array.from(a, String).join(",");
// Every element type: read, written in place, refused for another kind.
const kinds = [
  ["i8", Int8Array, [1, -2, 127, -128]],
  ["u8", Uint8Array, [1, 2, 255, 0]],
  ["i16", Int16Array, [-300, 2, 32767, -32768]],
  ["u16", Uint16Array, [65535, 0, 7, 1]],
  ["i32", Int32Array, [-1, 2 ** 31 - 1, 5, -(2 ** 31)]],
  ["u32", Uint32Array, [2 ** 32 - 1, 0, 9, 2 ** 31]],
  ["f32", Float32Array, [0.1, -2.5, 1e30, -0]],
  ["f64", Float64Array, [0.1, -2.5, 1e300, NaN]],
  ["i64", BigInt64Array, [-1n, 2n ** 50n, 5n, -(2n ** 40n)]],
  ["u64", BigUint64Array, [2n ** 52n, 0n, 3n, 2n ** 40n]],
];
for (const [t, T, vs] of kinds) {
  const at = host["at_" + t];
  const rev = host["rev_" + t];
  const a = new T(vs);
  twice(() => `${t}: ${at(a, 0)} ${at(a, 3)} ${at(a, 4)} ${at(a, -1)} ${at(a, "2")}`);
  twice(() => `${rev(a)} ${list(a)}`);
  // A part of a buffer: its own elements.
  twice(() => `${at(a.subarray(1, 3), 0)} ${rev(a.subarray(1, 3))} ${list(a)}`);
  const other = T === Float64Array ? Float32Array : Float64Array;
  twice(() => at(new other(2), 0));
  twice(() => rev(Array.from(a)));
}
// A Uint8Array's parameter takes a Uint8ClampedArray and an ArrayBuffer's bytes, not an Int8Array.
const buf = new Uint8Array([1, 2, 3]).buffer;
twice(() => `${host.rev_u8(buf)} ${host.at_u8(buf, 0)} ${host.at_u8(new Uint8ClampedArray([7, 8]), 1)} ${list(new Uint8Array(buf))}`);
twice(() => host.at_u8(new Int8Array(2), 0));
twice(() => host.rev_u8(new Uint8ClampedArray([1, 2, 3])));
// Anything else: the ordinary call's TypeError.
for (const v of [undefined, null, 1, "s", true, Symbol("x"), 1n, {}, () => 1, new DataView(new ArrayBuffer(8)), new ArrayBuffer(8), [1, 2]]) {
  twice(() => host.at_f32(v, 0));
}
twice(() => host.at_f32());
twice(() => host.rev_f32());
// Views at an offset into one buffer, empty ones.
const ab = new ArrayBuffer(32);
const mid = new Float32Array(ab, 8, 4);
mid.set([1, 2, 3, 4]);
twice(() => `${host.rev_f32(mid)} ${list(new Float32Array(ab))}`);
twice(() => `${host.rev_f64(new Float64Array(0))} ${host.at_f64(new Float64Array(0), 0)} ${host.at_f32(new Float32Array(ab, 32), 0)} ${host.rev_u8(new ArrayBuffer(0))}`);
// A view of a buffer made with `maxByteLength`.
const rab = new ArrayBuffer(16, { maxByteLength: 64 });
const lt = new Float32Array(rab);
twice(() => `${host.getMatrix(2, lt)} ${list(lt)} ${host.rev_f32(lt)} ${list(lt)}`);
// Optional views and numbers: null and undefined are none; a missing one is undefined.
const o = new Float64Array(3);
twice(() => `${host.optLen()} ${host.optLen(null)} ${host.optLen(undefined)} ${host.optLen(new Float32Array(5))}`);
twice(() => `${host.optFill(null, 1)} ${host.optFill(o, 2.5)} ${list(o)} ${host.optFill(undefined, Symbol("s"))}`);
twice(() => host.optFill(o));
twice(() => host.optFill(new Float32Array(1), 1));
twice(() => host.optLen([1]));
twice(() => JSON.stringify([host.optNums(), host.optNums(null, undefined, null), host.optNums(1.5, "7", 0), host.optNums(-0, 2 ** 32 + 3, "")]));
// Two views: of two buffers; of one buffer read twice; of one buffer, one written: refused at the
// later one, the function not called; an empty buffer shares no byte.
const x = new Float32Array([1, 2, 3, 4]);
const y = new Float32Array([5, 6]);
const d = new Float64Array([1, 2, 3]);
twice(() => `${host.copy(x, y)} ${list(x)} ${host.dot(d, d)} ${host.dot(d, d.subarray(1))}`);
twice(() => host.copy(x, x));
twice(() => host.copy(x.subarray(0, 2), x.subarray(2)));
twice(() => host.copy(new Float32Array(x.buffer, 4, 1), x));
twice(() => `${host.madd(2, x, x)} ${list(x)}`);
twice(() => `${host.madd(2, y, x)} ${list(x)}`);
const e = new ArrayBuffer(0);
twice(() => `${host.copy(new Float32Array(e), new Float32Array(e))} ${host.madd(1, new Float32Array(e), new Float32Array(e))}`);
// The kind is refused before the buffers are compared.
twice(() => host.copy(x, new Float64Array(x.buffer)));
twice(() => host.madd(Symbol("k"), x, x));
// A matrix written into a bigger array's part.
const big = new Float32Array(40);
twice(() => `${host.getMatrix(3, big.subarray(16, 32))} ${big[15]} ${big[16]} ${big[31]} ${big[32]}`);
twice(() => `${host.getMatrix(4, new Float32Array(3))} ${host.getMatrix(5, new Float32Array(0))}`);
