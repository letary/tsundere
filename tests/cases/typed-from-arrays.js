// A typed array made from an array or another typed array, and `set` from one, read at once
// (Cx::typed_array_from, Cx::set_from): every element type's conversion (narrowing to a float, the
// integers' wrap, Uint8ClampedArray's clamp and round to even) of every kind of number, and the
// conditions that send it to the iterator protocol or to the element-by-element path: an array's or a
// typed array's own or inherited `Symbol.iterator` replaced, the array iterator's `next` replaced (a
// typed array's iteration goes through it), a map function, holes, values that are no numbers (ToNumber
// of an object runs its valueOf, in order), a subclass, an empty source, sources at the boundary of
// a cell, a source that is a view of the target's bytes.
const KINDS = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array];
const NUMS = [0, -0, 1, -1, 1.5, 2.5, -1.5, 127, 128, 255, 256, -129, 32767, 32768, 65535, 65536, 2147483647, 2147483648, 4294967295, 4294967296, -2147483649, 1e20, -1e20, 3.4e38, 3.5e38, 1e-46, 0.1, Infinity, -Infinity, NaN, 5e-324];
const show = (t) => {
  const parts = [];
  for (let i = 0; i < t.length; i++) parts.push(Object.is(t[i], -0) ? "-0" : String(t[i]));
  return parts.join(",");
};

const ints = [];
for (let i = 0; i < 40; i++) ints.push((i * 37) & 511);
const dense = NUMS.slice();
for (const C of KINDS) {
  print(C.name, "from", show(C.from(NUMS)));
  print(C.name, "new", show(new C(NUMS)));
  const t = new C(NUMS.length + 2);
  t.set(NUMS, 1);
  print(C.name, "set", show(t));
  print(C.name, "ints", show(C.from(ints)));
  // From every other kind (its values as they are read).
  for (const D of KINDS) {
    const src = D.from(NUMS);
    const a = C.from(src), b = new C(src), c = new C(src.length);
    c.set(src);
    const s = show(a);
    print(C.name, "<-", D.name, s === show(b) && s === show(c) ? "same" : "DIFFER", s);
  }
}

// The conditions.
const arr = [1, 2.5, 3];
print("plain", show(Float32Array.from(arr)), show(new Int8Array(arr)));
print("empty", Float32Array.from([]).length, new Uint8Array([]).length, new Float64Array(new Int8Array(0)).length);
print("holes", show(Float32Array.from([1, , 3])), show(new Int16Array([, 2])));
const t3 = new Float64Array(3);
t3.set([4, , 6]);
print("set holes", show(t3));
const log = [];
const obj = { valueOf() { log.push("valueOf"); return 7; } };
print("objects", show(Float32Array.from([1, obj, "3", true, null, undefined, "x"])), log.join());
log.length = 0;
const t4 = new Int32Array(4);
t4.set([1, { valueOf() { log.push("v" + t4[0]); t4[0] = 99; return 2; } }, 3]);
print("set valueOf", show(t4), log.join());
print("map", show(Float32Array.from([1, 2, 3], (x, i) => x * 10 + i)), show(Uint8Array.from(new Float32Array([1.5, 2.5]), (x) => x * 2)));

// An own iterator on the source.
const own = [1, 2, 3];
own[Symbol.iterator] = function* () { yield 9; yield 8; };
print("own iterator", show(Float32Array.from(own)), show(new Float32Array(own)));
const ownT = new Uint8Array([1, 2, 3]);
ownT[Symbol.iterator] = function* () { yield 5; };
print("own typed iterator", show(Float32Array.from(ownT)), show(new Float32Array(ownT)));
// set ignores iterators.
const t5 = new Float32Array(3);
t5.set(own);
print("set own", show(t5));

// The array's prototype iterator replaced, then put back.
const values = Array.prototype[Symbol.iterator];
Array.prototype[Symbol.iterator] = function* () { for (let i = this.length - 1; i >= 0; i--) yield this[i]; };
print("reversed", show(Float32Array.from([1, 2, 3])), show(new Int8Array([4, 5, 6])));
Array.prototype[Symbol.iterator] = values;
print("back", show(Float32Array.from([1, 2, 3])));

// The typed arrays' iterator replaced on %TypedArray%.prototype, on one prototype, and the array
// iterator's next.
const TA = Object.getPrototypeOf(Int8Array.prototype);
const tvalues = TA[Symbol.iterator];
TA[Symbol.iterator] = function* () { yield this.length; };
print("typed iterator", show(Float32Array.from(new Int8Array([1, 2, 3]))), show(new Float32Array(new Int8Array([1, 2]))));
TA[Symbol.iterator] = tvalues;
Int8Array.prototype[Symbol.iterator] = function* () { yield -1; };
print("one prototype", show(Float32Array.from(new Int8Array([1, 2, 3]))), show(Float32Array.from(new Uint8Array([1, 2, 3]))));
delete Int8Array.prototype[Symbol.iterator];
print("deleted", show(Float32Array.from(new Int8Array([1, 2, 3]))));
// (A replaced `next` is not seen when an array is iterated: interp/iter.rs, a known difference;
// the sources are made before.)
const AIP = Object.getPrototypeOf([][Symbol.iterator]());
const next = AIP.next;
const i8 = new Int8Array([1, 2, 3]), u8 = new Uint8Array([4]);
AIP.next = function () { const r = next.call(this); if (!r.done) r.value = r.value * 2; return r; };
print("next replaced", show(Float32Array.from(i8)), show(new Float64Array(u8)));
AIP.next = next;
print("next back", show(Float32Array.from(new Int8Array([1, 2, 3]))));
// A getter as the iterator: the protocol (it runs).
Object.defineProperty(Float64Array.prototype, Symbol.iterator, { configurable: true, get() { log.push("getter"); return tvalues; } });
log.length = 0;
print("getter", show(Float32Array.from(new Float64Array([1, 2]))), log.join());
delete Float64Array.prototype[Symbol.iterator];

// A subclass made by `new`.
class F32 extends Float32Array {}
const f = new F32([1, 2, 3]);
print("subclass", f instanceof F32, f.constructor === F32, show(f), Object.getPrototypeOf(f) === F32.prototype);

// Lengths at the boundary of a cell (464 bytes).
for (const n of [115, 116, 117, 58, 59]) {
  const src = [];
  for (let i = 0; i < n; i++) src.push(i + 0.5);
  const a = Float32Array.from(src), b = Float64Array.from(src);
  print("n", n, a.length, a[n - 1], a.buffer.byteLength, b.length, b[n - 1], b.buffer.byteLength);
}

// set from a view of the same bytes, both ways, and from itself.
const u = Uint8Array.of(1, 2, 3, 4, 5, 6, 7, 8);
u.set(u.subarray(0, 6), 2);
print("overlap up", show(u));
const u2 = Uint8Array.of(1, 2, 3, 4, 5, 6, 7, 8);
u2.set(u2.subarray(2), 0);
print("overlap down", show(u2));
const w = Uint16Array.of(258, 772, 1286);
const w8 = new Uint8Array(w.buffer);
w8.set(w, 0);
print("other type, same bytes", show(w8), show(w));
const self = Float32Array.of(1, 2, 3);
self.set(self);
print("itself", show(self));
// set's errors before anything is read.
try { new Float32Array(2).set([1, 2, 3]); } catch (e) { print(e.constructor.name); }
try { new Float32Array(2).set([1], -1); } catch (e) { print(e.constructor.name); }
try { Float32Array.from(null); } catch (e) { print(e.constructor.name); }
try { Float32Array.from([1], 5); } catch (e) { print(e.constructor.name); }
