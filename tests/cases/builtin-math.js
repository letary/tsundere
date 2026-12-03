// Math: floor, ceil, abs, min, max, pow and PI (sqrt is in builtins.js). Each argument goes
// through ToNumber; -0 is shown by `neg0`. min and max convert every argument, NaN wins, and -0
// is below +0. pow is Number::exponentiate: a NaN exponent and ±1 to an infinite power are NaN.
const neg0 = (x) => x === 0 && 1 / x < 0;
const inf = 1 / 0;
const nan = 0 / 0;
print(Math.floor(1.5), Math.floor(-1.5), Math.floor(2), Math.floor(-0.5), neg0(Math.floor(-0)), Math.floor(nan));
print(Math.floor(inf), Math.floor(-inf), Math.floor("2.7"), Math.floor(null), Math.floor(), Math.floor(true), Math.floor(1e300));
print(Math.floor(2147483648.5), Math.floor(-2147483648.5), Math.floor(4294967296.25), Math.floor(0.9999999999999999));
print(Math.ceil(1.2), Math.ceil(-1.2), neg0(Math.ceil(-0.5)), neg0(Math.ceil(-0)), Math.ceil(5), Math.ceil(nan), Math.ceil(" 7.1 "));
print(Math.ceil(-inf), Math.ceil(2147483646.5), Math.ceil(2147483647.5), Math.ceil(-2147483649.5));
print(Math.abs(-3), Math.abs(3), neg0(Math.abs(-0)), Math.abs(-1.5), Math.abs(nan), Math.abs(-inf), Math.abs("-2"));
print(Math.abs(null), Math.abs(), Math.abs(-2147483648), Math.abs(-2147483647), Math.abs(""), Math.abs("x"));
// max and min
print(Math.max(), Math.min(), Math.max(1, 2, 3), Math.min(1, 2, 3), Math.max(-1, -2), Math.min(-1, -2));
print(Math.max(nan, 1), Math.max(1, nan), Math.min(nan, 1), Math.min(1, nan), Math.max(1, 2, nan, 3));
print(neg0(Math.max(-0, 0)), neg0(Math.max(0, -0)), neg0(Math.min(0, -0)), neg0(Math.min(-0, 0)), neg0(Math.max(-0, -0)));
print(Math.max("3", 2), Math.max(undefined, 1), Math.max(null, -1), Math.min(true, 2), Math.max(inf, 1), Math.min(-inf, 1));
print(Math.max(5), Math.min(5), Math.max(1.5, 1), Math.min(2, 1.5), Math.max(3, 1, 4, 1, 5, 9, 2, 6, 5, 3, 5));
// pow
print(Math.pow(2, 10), Math.pow(2, -1), Math.pow(-2, 3), Math.pow(4, 0.5), Math.pow(0, 0), Math.pow(10, 15));
print(Math.pow(nan, 0), Math.pow(1, nan), Math.pow(1, inf), Math.pow(-1, -inf), Math.pow(nan, 1), Math.pow(2, inf));
print(Math.pow(0.5, inf), Math.pow(0.5, -inf), Math.pow(0, -1), Math.pow(-0, -1), Math.pow(-0, -2), Math.pow(-8, 1 / 3));
print(Math.pow(inf, -1), Math.pow(-inf, 3), Math.pow(-inf, 2), neg0(Math.pow(-inf, -3)), neg0(Math.pow(-0, 3)));
print(Math.pow("2", "3"), Math.pow(), Math.pow(2), Math.pow(-1, 0.5), Math.pow(1, -inf), Math.pow(-2, -2));
// PI
print(Math.PI, typeof Math.PI, Math.PI * 2, Math.floor(Math.PI * 1000));
// the results are numbers that serve as indices
const arr = [10, 20, 30];
print(arr[Math.floor(1.7)], arr[Math.ceil(0.2)], arr[Math.abs(-2)], arr[Math.max(0, 1)], arr[Math.min(2, 5)], arr[Math.pow(2, 1)]);
let sum = 0;
for (let i = 0; i < 1000; i++) sum += arr[Math.floor(i / 400)];
print(sum);
// a function's `length`: the parameters its spec lists before the optional ones
print(Math.max.length, Math.min.length, Math.pow.length, Math.abs.length, Math.floor.length, Math.sqrt.length);
print(print.length, now.length, Error.length, TypeError.length, RangeError.length);
print([].push.length, [].pop.length, [].forEach.length, [].map.length, [].filter.length, [].indexOf.length, [].join.length, [].slice.length);
print("".charCodeAt.length, "".indexOf.length, "".slice.length, "".toUpperCase.length);
print(function (a, b, c) {}.length, ((x) => x).length, (() => 0).length);
