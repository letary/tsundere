// @env: TSUN_HOST=1
// Calls of typed host functions of views (tsun-dev's `host`, TSUN_HOST=1) from `CallH` sites, the
// fast entry's and the ordinary call's alike: the arguments' conversions before anything is lent
// (a number's `valueOf`, which may write the array, runs first, once, in order; a refusal names
// the first argument refused); too few arguments (a TypeError, or `Missing::Empty`'s answer); a
// function that throws once it has written its view (the views given back: the next call lends
// them again); a function that is no leaf, which calls back into JS when it is lent no view
// (an optional one given null), and whose JS calls functions of views in turn; one whose result
// runs JS once the views are given back, which may write the same buffer and lend it again; a
// leaf; a text result made from the bytes while they are lent; one site whose callee changes
// between functions of views and of numbers. Under node (--bless) `host` is a model of the same
// functions in JS: the expected output.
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
const log = [];
const obj = (name, v, then) => ({
  valueOf() {
    log.push(name);
    if (then) then();
    return v;
  },
});
const logged = (f) => () => {
  log.length = 0;
  const r = show(f);
  return `${r} | ${log.join(",")}`;
};
// Conversions first, in order, before the views are lent: a `valueOf` that writes the array.
const m = new Float32Array(16);
twice(logged(() => (host.getMatrix(obj("id", 7, () => (m[0] = -1, m[1] = -2)), m), `${m[0]} ${m[1]} ${m[15]}`)));
const p = new Float32Array([1, 2]);
const q = new Float32Array([1, 1]);
twice(logged(() => `${host.madd(obj("k", 0.5, () => (p[0] = 4)), p, q)} ${list(q)}`));
// The first argument refused is the one named; a later one is not converted.
twice(logged(() => host.getMatrix(Symbol("s"), [1])));
twice(logged(() => host.getMatrix(obj("id", 1), [1])));
twice(logged(() => host.madd(obj("k", 1), new Float64Array(1), obj("out", 1))));
twice(logged(() => host.madd(obj("k", 1), q, q)));
// Too few arguments: a TypeError; `Missing::Empty` (matE): its result's empty value, uncalled.
twice(() => host.getMatrix(1));
twice(() => host.getMatrix());
twice(() => `${host.matE()} ${host.matE(3)} ${host.matE(3, q)} ${list(q)}`);
// More arguments than parameters: the rest are not looked at.
twice(() => `${host.at_f32(q, 1, Symbol("x"), {})} ${host.leafSum(q, "more")}`);
// A function that throws after writing its view, and the view lent again at once.
const c = new Float32Array([0, 0, 0]);
twice(() => host.checked(c));
twice(() => `${list(c)} ${host.checked(c.subarray(1))} ${list(c)}`);
// Not a leaf: given no view (null) it calls `handler`, whose JS calls functions of views.
globalThis.handler = (x) => {
  const v = new Float32Array(4);
  host.getMatrix(x, v);
  host.rev_f32(v);
  return v[0] + host.optLen(v) + host.viewCall(x + 1, v) + v[0];
};
const w = new Float32Array(2);
twice(() => `${host.viewCall(4, null)} ${host.viewCall(5, w)} ${list(w)} ${host.viewCall(6)}`);
// Nested: the callback calls the function again, a few levels down.
let depth = 0;
globalThis.handler = (x) => (++depth < 4 ? host.viewCall(x * 2, null) + 1 : x);
twice(() => {
  depth = 0;
  return `${host.viewCall(1, undefined)} ${depth}`;
});
// What the callback throws is thrown on; the function was lent no view.
globalThis.handler = (x) => {
  throw new RangeError("from handler " + x);
};
twice(() => host.viewCall(2, null));
twice(() => host.viewCall(3, w) + " " + list(w));
// The result runs JS once the view is given back: the callback writes the same array and lends
// it to another function again.
const s = new Float32Array([1, 2, 3]);
globalThis.handler = (n) => {
  s[0] = 100;
  host.rev_f32(s);
  return n * 10;
};
twice(() => `${host.viewThen(s)} ${list(s)}`);
globalThis.handler = () => {
  throw new Error("lost");
};
twice(() => `${host.viewThen(s)} ${list(s)}`);
// A leaf; a text result made from the bytes while they are lent.
twice(() => `${host.leafSum(s)} ${host.leafSum(new Float32Array(0))}`);
twice(() => `${host.ascii(new Uint8Array([104, 105]))} ${host.ascii(new Uint8Array([0xff, 0x41]))} ${host.ascii(new TextEncoderLike("ok").buffer)}`);
function TextEncoderLike(text) {
  this.buffer = new Uint8Array(Array.from(text, (ch) => ch.charCodeAt(0))).buffer;
}
// One site, the callee changing between functions of views and of numbers.
const fs = [host.getMatrix, host.mul, host.rev_f32, host.at_f32, host.copy];
const t = new Float32Array([3, 4]);
let out = "";
for (let i = 0; i < 15; i++) out += show(() => fs[i % 5](i % 2 ? t : 2, t)) + ";";
print(out, list(t));
// A hot site, the views of a few arrays in turn.
const arrays = [new Float32Array(16), new Float32Array(new ArrayBuffer(64)), new Float32Array(20).subarray(4)];
let sum = 0;
for (let i = 0; i < 300; i++) {
  const a = arrays[i % 3];
  host.getMatrix(i, a);
  sum += a[0] + a[15] + host.leafSum(a);
}
print(sum);
