// The transcendental Math functions: their special values (NaN, ±0, ±Infinity, the domain
// edges) and ordinary arguments, which are V8's to the last bit (fdlibm). The constants, and
// each function's `length`.
const neg0 = (x) => (x === 0 && 1 / x < 0 ? "-0" : x);
const specials = [NaN, 0, -0, Infinity, -Infinity, 1, -1, 0.5, -0.5, 2, 10, 1e-300, 1e300];
const fns = [Math.acos, Math.acosh, Math.asin, Math.asinh, Math.atan, Math.atanh, Math.cbrt, Math.cos, Math.cosh, Math.exp, Math.expm1,
  Math.log, Math.log10, Math.log1p, Math.log2, Math.sin, Math.sinh, Math.tan, Math.tanh];
const names = ["acos", "acosh", "asin", "asinh", "atan", "atanh", "cbrt", "cos", "cosh", "exp", "expm1", "log", "log10", "log1p", "log2", "sin", "sinh", "tan", "tanh"];
for (let k = 0; k < fns.length; k++) {
  let line = names[k];
  for (let i = 0; i < specials.length; i++) line += " " + neg0(fns[k](specials[i]));
  print(line);
}
// ordinary arguments
print(Math.exp(1) === Math.E, Math.exp(-1), Math.exp(10), Math.exp(709.7), Math.exp(710), Math.exp(-745), Math.exp(-746), Math.exp(0.5), Math.exp(-0.3));
print(Math.log(Math.E), Math.log(2), Math.log(10), Math.log(0.1), Math.log(1e-320), Math.log2(8), Math.log2(1024), Math.log2(3), Math.log10(1000), Math.log10(2));
print(Math.log1p(1e-10), Math.log1p(-0.5), Math.log1p(1), Math.expm1(1e-10), Math.expm1(1), Math.expm1(-1), Math.cbrt(27), Math.cbrt(-8), Math.cbrt(2), Math.cbrt(1e-310));
print(Math.sinh(1), Math.sinh(-2), Math.sinh(30), Math.cosh(1), Math.cosh(-2), Math.cosh(710), Math.tanh(0.5), Math.tanh(-3), Math.tanh(30), Math.tanh(1e-10));
print(Math.asinh(1), Math.asinh(-1e10), Math.acosh(2), Math.acosh(1e10), Math.atanh(0.5), Math.atanh(-0.9), Math.acos(0.5), Math.asin(0.5), Math.atan(1), Math.atan(-1e20));
print(Math.sin(Math.PI / 2), Math.cos(Math.PI), Math.sin(Math.PI), Math.tan(Math.PI / 4), Math.cos(Math.PI / 3), Math.sin(1e10), Math.tan(1.5707963267948966));
// atan2: the signs pick the quadrant; zeros and infinities each have their answer
const ys = [0, -0, 1, -1, Infinity, -Infinity, NaN];
for (let i = 0; i < ys.length; i++) {
  let line = "atan2 " + ys[i];
  for (let j = 0; j < ys.length; j++) line += " " + neg0(Math.atan2(ys[i], ys[j]));
  print(line);
}
print(Math.atan2(1, 2), Math.atan2(-3, -4), Math.atan2(1e300, 1e-300), Math.atan2(1e300, -1e-300), Math.atan2(-1e-300, -1e300), Math.atan2("1", "1"), Math.atan2());
// pow (Number::exponentiate): NaN exponent, ±1 to an infinite power
print(Math.pow(2, 0.5), Math.pow(-8, 1 / 3), Math.pow(1, Infinity), Math.pow(-1, -Infinity), Math.pow(NaN, 0), Math.pow(0, -0), neg0(Math.pow(-0, 3)));
// the constants
print(Math.E, Math.LN10, Math.LN2, Math.LOG10E, Math.LOG2E, Math.PI, Math.SQRT1_2, Math.SQRT2);
print(Math.SQRT2 * Math.SQRT2, Math.SQRT1_2 * Math.SQRT2, Math.LN2 * Math.LOG2E, Math.LN10 * Math.LOG10E, typeof Math.E);
let lengths = "";
for (let k = 0; k < fns.length; k++) lengths += fns[k].length;
print(lengths, Math.atan2.length, Math.hypot.length, Math.imul.length, Math.random.length, Math.round.length, Math.sign.length);
// arguments go through ToNumber, in order; extra arguments are ignored
print(Math.exp("1") === Math.E, Math.log(null), Math.log(true), Math.cbrt(" 8 "), Math.sinh(undefined), Math.tanh(false), Math.log10("1e3", 5));
