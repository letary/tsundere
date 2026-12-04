// Typed arrays whose bytes are their own (core/src/typedarray.rs, "Where the bytes are"): the
// bytes in the array's cell up to 464 of them, its ArrayBuffer made when first asked for and the same
// object from then on (properties on it, a WeakMap key), views of it sharing the bytes (subarray,
// another type, a DataView), a buffer or a view kept after the array is gone, slices (the bytes, a
// NaN's bits kept), set onto itself through views, the lengths at the boundary of the cell for every
// element type.
const p = print;

for (const n of [0, 1, 3, 16, 115, 116, 117, 200]) {
  const t = new Float32Array(n);
  for (let i = 0; i < n; i++) t[i] = i * 1.5;
  const b = t.buffer;
  p(n, t.length, t.byteLength, t.byteOffset, b.byteLength, b === t.buffer, b instanceof ArrayBuffer, ArrayBuffer.isView(t));
  if (n > 2) {
    const sub = t.subarray(1, 3);
    sub[0] = 42;
    p("sub", t[1], sub.buffer === b, sub.byteOffset, sub.length);
    const u8 = new Uint8Array(b);
    p("u8", u8.length, u8[4], u8[5], u8[6], u8[7]);
    u8[7] = 0x41;
    p("after u8", t[1]);
    const dv = new DataView(b, 4);
    p("dv", dv.getFloat32(0, true));
    const sl = b.slice(4, 12);
    p("slice", sl.byteLength, new Float32Array(sl)[0], new Float32Array(sl)[1]);
  }
}
// Buffer asked for after the array changed, and the array changed after.
{
  const t = new Uint8Array(8);
  t[0] = 7;
  const b = t.buffer;
  t[1] = 9;
  const v = new Uint8Array(b);
  p("late", v[0], v[1], v.buffer === b);
  v[2] = 5;
  p("late2", t[2]);
}
// A buffer kept, the array dropped.
let kept;
{
  let t = new Int16Array(4);
  t[3] = -2;
  kept = t.buffer;
  t = null;
}
for (let i = 0; i < 1000; i++) new Int16Array(4).fill(i);
p("kept", new Int16Array(kept)[3], kept.byteLength);
// A subarray kept, the array and its buffer dropped.
let subk;
{
  const t = new Float64Array([1, 2, 3, 4]);
  subk = t.subarray(2);
}
for (let i = 0; i < 1000; i++) new Float64Array(4).fill(i);
p("subk", subk[0], subk[1], subk.length, subk.byteOffset, subk.buffer.byteLength);
// Properties on the buffer, identity through a WeakMap.
{
  const t = new Float32Array(3);
  const wm = new WeakMap();
  t.buffer.tag = "x";
  wm.set(t.buffer, 1);
  p("props", t.buffer.tag, wm.has(t.buffer), wm.get(t.buffer));
}
// slice of the same type (bytes), of a subarray, with NaN bits.
{
  const t = new Float32Array(4);
  const bytes = new Uint8Array(t.buffer);
  bytes[0] = 1; bytes[1] = 0; bytes[2] = 0xc0; bytes[3] = 0x7f;
  const s = t.slice(0, 2);
  const sb = new Uint8Array(s.buffer);
  p("nan bits", sb[0], sb[1], sb[2], sb[3]);
  const s2 = t.subarray(1).slice(1);
  p("sub slice", s2.length, s2.byteOffset);
}
// toString, keys, JSON, Object.keys, freeze refuses.
{
  const t = Int8Array.of(1, -2, 3);
  p(String(t), JSON.stringify(t), Object.keys(t).join(), Object.prototype.toString.call(t), Object.prototype.toString.call(t.buffer));
  try { Object.freeze(t); p("frozen"); } catch (e) { p(e.constructor.name); }
  p(Object.isFrozen(new Int8Array(0)), Object.isExtensible(t));
}
// set onto itself through a view of its buffer.
{
  const t = Uint8Array.of(1, 2, 3, 4, 5, 6);
  t.set(t.subarray(0, 4), 2);
  p("self set", Array.from(t).join());
  const u = Uint16Array.of(1, 2, 3, 4);
  const v8 = new Uint8Array(u.buffer, 2, 4);
  u.set(v8, 0);
  p("cross set", Array.from(u).join());
}
// map / filter / slice / with / toReversed make arrays whose bytes are their own.
{
  const t = Float32Array.of(1, 2, 3, 4);
  const m = t.map((x) => x * 2);
  const f = t.filter((x) => x > 1);
  p(m.join(), f.join(), m.buffer.byteLength, f.buffer.byteLength, t.toReversed().join(), t.with(0, 9).join());
}
// Each element type at the boundary of the cell.
for (const C of [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array]) {
  const max = 464 / C.BYTES_PER_ELEMENT;
  for (const n of [max - 1, max, max + 1]) {
    const t = new C(n);
    t[n - 1] = 3;
    const b = t.buffer;
    p(C.name, n, t[n - 1], b.byteLength, new C(b)[n - 1]);
  }
}
// A typed array's prototype changed, a property of its own.
{
  const t = new Float32Array(2);
  t.foo = 1;
  Object.setPrototypeOf(t, null);
  p(t.foo, Object.getPrototypeOf(t));
}
// An exception path: a too long one.
try { new Float64Array(2 ** 40); } catch (e) { p(e.constructor.name); }
try { new Float32Array(-1); } catch (e) { p(e.constructor.name); }
