// The Math functions with exact answers: round (a tie toward +Infinity, -0 for -0.5 <= x < 0),
// trunc, sign, fround (the nearest float32), f16round (the nearest binary16), imul (the low
// 32 bits of the product), clz32 (the leading zeros of ToUint32), hypot (V8's scaled,
// compensated sum: every argument converted, Infinity before NaN).
const neg0 = (x) => (x === 0 && 1 / x < 0 ? "-0" : x);
const xs = [0, -0, 0.5, -0.5, 1.5, -1.5, 2.5, -2.5, 0.49999999999999994, -0.49999999999999994, 0.4, -0.6, 4503599627370495.5, -4503599627370495.5,
  4503599627370497, 1e300, -1e-300, 2147483647.5, -2147483648.5, NaN, Infinity, -Infinity];
let r = "round";
let t = "trunc";
let s = "sign";
for (let i = 0; i < xs.length; i++) {
  r += " " + neg0(Math.round(xs[i]));
  t += " " + neg0(Math.trunc(xs[i]));
  s += " " + neg0(Math.sign(xs[i]));
}
print(r);
print(t);
print(s);
print(Math.round("2.5"), Math.round(null), Math.round(), Math.trunc("-7.9"), Math.sign("-3"), Math.sign(true), neg0(Math.ceil(-0.5)), neg0(Math.floor(-0)));
// fround and f16round
const fs = [0, -0, 1, 0.1, -0.1, 1.337, 5.5, 65504, 65519.99, 65520, -65520, 1e-8, 5.960464477539063e-8, 2.9802322387695312e-8, 3e-8, 1e40, 3.4028235677973366e38, 16777217, NaN, Infinity];
let fr = "fround";
let hr = "f16round";
for (let i = 0; i < fs.length; i++) {
  fr += " " + neg0(Math.fround(fs[i]));
  hr += " " + neg0(Math.f16round(fs[i]));
}
print(fr);
print(hr);
print(Math.f16round(1.0009765625), Math.f16round(1.00048828125), Math.f16round(1.0014648437500001), Math.f16round(2049), Math.f16round(2051), Math.f16round(0.00006103515625));
// imul and clz32
print(Math.imul(3, 4), Math.imul(-5, 12), Math.imul(0xffffffff, 5), Math.imul(0x7fffffff, 2), Math.imul(65536, 65536), Math.imul(2.9, 3.9), Math.imul("3", "-2"), Math.imul(), Math.imul(NaN, 5));
print(Math.clz32(0), Math.clz32(1), Math.clz32(-1), Math.clz32(0x80000000), Math.clz32(4294967296), Math.clz32(0.5), Math.clz32(NaN), Math.clz32(Infinity), Math.clz32("256"), Math.clz32());
// hypot
print(Math.hypot(), Math.hypot(3, 4), Math.hypot(-3), Math.hypot(1, 1), Math.hypot(1e200, 1e200), Math.hypot(1e-200, 1e-200), Math.hypot(3, 4, 12), Math.hypot(0.1, 0.2, 0.3));
print(Math.hypot(NaN, Infinity), Math.hypot(Infinity, NaN), Math.hypot(NaN, 1), Math.hypot(-Infinity), neg0(Math.hypot(-0)), neg0(Math.hypot(-0, -0)), Math.hypot("3", "4"), Math.hypot(1, 2, 3, 4, 5, 6, 7, 8, 9, 10));
// abs, ceil, floor, max, min on the same edges
print(neg0(Math.abs(-0)), Math.abs(-Infinity), neg0(Math.max(-0, 0)), neg0(Math.min(0, -0)), Math.max(NaN, Infinity), neg0(Math.ceil(-0.9)), Math.floor(-0.1), Math.ceil(4503599627370495.5));
// a clamp, a lerp, a snap: integer-valued results used as indices
const grid = [];
for (let i = 0; i < 8; i++) grid.push(i * 10);
const clamp = (x, lo, hi) => Math.min(hi, Math.max(lo, x));
const snap = (x, step) => Math.round(x / step) * step;
let picks = "";
for (let i = -2; i < 11; i++) picks += grid[clamp(Math.trunc(i * 0.75), 0, 7)] + ",";
print(picks, snap(17, 5), snap(-17.5, 5), snap(2.5, 1), snap(-2.5, 1), Math.sign(-0.0001) * Math.ceil(Math.abs(-2.2)));
