// @engine: a NaN's bits are the engine's: node keeps a NaN's payload where the engine reads a typed array's element as the canonical NaN
// A NaN's bits through the paths that read a source at once (Cx::typed_array_from, Cx::set_from)
// are what writing its values one by one gives: `from`, `new`, `set` and element writes of the same
// source make the same bytes, for a typed array holding NaNs with payloads, an array of those values,
// and an array of the NaNs arithmetic makes (the hardware's default one, negative on x64).
const f64 = new Float64Array(3);
const w = new Uint32Array(f64.buffer);
w[0] = 1;
w[1] = 0x7ff80000;
w[3] = 0xfff80000;
f64[2] = 0 / 0;
const zero = f64[0] - f64[0];
const made = [zero / zero, -(zero / zero), NaN, Infinity - Infinity];
const bytes = (t) => Array.from(new Uint8Array(t.buffer, t.byteOffset, t.byteLength)).join(".");
for (const [name, src] of [["typed", f64], ["its values", Array.from(f64)], ["made", made], ["f32", Float32Array.from(made)]]) {
  for (const C of [Float32Array, Float64Array, Uint8ClampedArray, Int32Array]) {
    const a = C.from(src), b = new C(src), c = new C(src.length), d = new C(src.length);
    c.set(src);
    for (let i = 0; i < src.length; i++) d[i] = src[i];
    const same = bytes(a) === bytes(b) && bytes(b) === bytes(c) && bytes(c) === bytes(d);
    print(name, C.name, same ? "same" : "DIFFER " + [bytes(a), bytes(b), bytes(c), bytes(d)].join(" | "));
  }
}
