// @jit: make3, make16, makeN, from16, set16, back, wpos, edge
// Compiled code's own forms of typed arrays' builtins (plan::natives, interp/jit.rs "Typed arrays"):
// `new Float32Array(n)` made inline (its length a constant) or by the VM's lean form, `T.from(x)`,
// `t.set(x)` and `Array.from(t)` as lean calls, each only when the callee is the builtin (its native
// function, whatever global holds it) and the operands are what the lean form takes; anything else is
// the call. The cases that must take the call: a source with holes or non-numbers, a replaced iterator,
// a global replaced by another function, a typed array's constructor of another type under the name,
// a length that does not fit a cell, a negative or fractional one, a subclass, a typed array whose
// buffer is asked for after it was made inline.
function make3(k: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < k; i++) {
    const v = new Float32Array(3);
    v[0] = i;
    s += v[0] + v[1] + v.length;
  }
  return s;
}
function make16(k: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < k; i++) {
    const v = new Float64Array(16);
    v[15] = i * 0.5;
    s += v[15] + v.byteLength;
  }
  return s;
}
function makeN(n: number): number {
  let s = 0;
  for (let i: i32 = 0; i < 3; i++) {
    const v = new Uint8Array(n);
    s += v.length + (v.length > 0 ? v[0] : 0);
  }
  return s;
}
function from16(src: any): number {
  let s = 0;
  for (let i: i32 = 0; i < 4; i++) {
    const t = Float32Array.from(src);
    s += t.length + (t.length > 1 ? t[1] : 0);
  }
  return s;
}
function set16(dst: any, src: any): number {
  let s = 0;
  for (let i: i32 = 0; i < 4; i++) {
    dst.set(src);
    s += dst[0];
  }
  return s;
}
function back(t: any): number {
  let s = 0;
  for (let i: i32 = 0; i < 4; i++) {
    const a = Array.from(t);
    s += a.length + (a.length > 2 ? a[2] : 0);
  }
  return s;
}
function wpos(k: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < k; i++) {
    const v = new Float32Array(3);
    v[0] = i;
    v[2] = 2;
    s += v[0] + v[1] + v[2];
  }
  return s;
}
function edge(buf: Float32Array, src: f64[]): number {
  let s = 0;
  for (let i: i32 = 0; i < 4; i++) {
    buf.set(src);
    const c = Float32Array.from(buf);
    s += c[3] + buf[2];
  }
  return s;
}
const m: f64[] = [];
for (let i = 0; i < 16; i++) m.push(i * 1.25);
print(make3(100), make16(100), wpos(50));
print(makeN(4), makeN(0), makeN(500), makeN(116 * 4), makeN(2.5 as any), makeN("3" as any));
try { makeN(-1); } catch (e) { print((e as Error).constructor.name); }
print(from16(m), from16([1, 2, 3]), from16(new Int8Array([5, -6, 7])), from16([1, , 3]), from16(["4", "5"]), from16({ length: 2, 0: 1, 1: 9 }));
const f32 = new Float32Array(16);
print(set16(f32, m), set16(f32, [7, 8]), set16(f32, new Uint8Array([200, 1])), set16(f32, ["9"]), set16(new Int8Array(4), [300, -129]));
try { set16(f32, new Array(20).fill(1)); } catch (e) { print((e as Error).constructor.name); }
try { set16({ set: null }, m); } catch (e) { print((e as Error).constructor.name); }
print(back(new Float32Array([1, 2, 3.5])), back(new Uint16Array([65535, 1, 2, 3])), back([1, 2, 3]), back("abc"));
print(edge(new Float32Array(16), m), edge(new Float32Array(4), [1.5, 2.5, 3.5, 4.5]));
// The made arrays behave as any: their buffer, views of it.
const v3 = new Float32Array(3);
const keep = v3.buffer;
print(keep.byteLength, new Uint8Array(keep).length, v3.subarray(1).length);
// Iterators replaced: `from` and `Array.from` iterate; `set` does not.
const AV = Array.prototype[Symbol.iterator];
Array.prototype[Symbol.iterator] = function* () { yield 42; };
print(from16([1, 2, 3]), from16(m));
Array.prototype[Symbol.iterator] = AV;
const TA = Object.getPrototypeOf(Int8Array.prototype);
const TV = TA[Symbol.iterator];
TA[Symbol.iterator] = function* () { yield 7; yield 8; yield 9; };
print(from16(new Int8Array([1, 2, 3])), back(new Float32Array([1, 2, 3])), set16(new Float32Array(3), new Int8Array([4, 5, 6])));
TA[Symbol.iterator] = TV;
// The globals replaced: the callee is no builtin any more (the hint was the old one).
const RealF32 = Float32Array;
(Float32Array as any) = function (n: any) { return { length: -1, 0: -1, 1: -1, byteLength: -1 }; };
(Float32Array as any).from = (x: any) => ({ length: 100, 1: 100 });
print(make3(3), wpos(2), from16(m));
(Float32Array as any) = Int16Array;
print(make3(3), from16([1.5, 70000]));
(Float32Array as any) = RealF32;
print(make3(3), from16(m));
// A subclass's from and new.
class F extends Float32Array {}
const sub = new F([1, 2]);
print(sub instanceof F, sub.length, Object.getPrototypeOf(sub) === F.prototype);
// Array.from with another `this` makes that.
class MyArray extends Array {}
const ma = MyArray.from(new Float32Array([1, 2]));
print(ma instanceof MyArray, ma.length, ma[1]);
// Dense sources of both kinds into every element type, by `from`, `new` and `set`.
const di: i32[] = [0, -1, 127, 128, 255, 256, -129, 70000, 2147483647, -2147483648];
const dd: f64[] = [0, -0, 1.5, 2.5, -1.5, 255.5, 1e10, -1e10, NaN, Infinity];
for (const C of [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array]) {
  for (const src of [di, dd]) {
    const t = new C(src.length);
    t.set(src);
    print(C.name, Array.from(C.from(src)).join(), Array.from(new C(src)).join() === Array.from(t).join());
  }
}
