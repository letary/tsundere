// toFixed, toPrecision, toExponential: rounded from the double's exact value (1.005 is below
// 1.005, so it rounds down), a tie to the larger magnitude; the digit counts go through
// ToIntegerOrInfinity and are checked against V8's ranges; NaN and the infinities print as
// ToString (toFixed checks its range first); from 1e21 on toFixed is ToString.
print((1.005).toFixed(2), (0.5).toFixed(0), (1e21).toFixed(2), (25).toPrecision(1), (1.45).toFixed(1), (2.5).toFixed(0), (-2.5).toFixed(0));
print((1.255).toFixed(2), (8.345).toFixed(2), (10.235).toFixed(2), (0.000001).toFixed(7), (123.456).toFixed(), (0).toFixed(2), (-0).toFixed(2));
print((-0.0000001).toFixed(2), (-1.5).toFixed(0), (999.995).toFixed(2), (0.1).toFixed(20), (1e20).toFixed(2), (999999999999999900000).toFixed(1));
print((-1e21).toFixed(3), (1.23e-10).toFixed(3), (5e-324).toFixed(2), (1.7976931348623157e308).toFixed(1).length, (0.5).toFixed(100).length);
print((NaN).toFixed(2), (Infinity).toFixed(1), (-Infinity).toFixed(), (12.5).toFixed(1.9), (12.5).toFixed("1"), (12.5).toFixed(null), (12.5).toFixed(NaN));
// toPrecision
print((25).toPrecision(1), (35).toPrecision(1), (123.456).toPrecision(4), (0.000123).toPrecision(2), (1e-7).toPrecision(2), (123456).toPrecision(2));
print((0.000001).toPrecision(1), (0.0000001).toPrecision(1), (1e21).toPrecision(3), (1e21).toPrecision(22), (99.99).toPrecision(3), (9.5).toPrecision(1));
print((0).toPrecision(1), (0).toPrecision(5), (-0).toPrecision(3), (-1.5).toPrecision(1), (1.5).toPrecision(100).length, (123).toPrecision(3));
print((123.456).toPrecision(), (NaN).toPrecision(0), (Infinity).toPrecision(200), (5e-324).toPrecision(3), (1.7976931348623157e308).toPrecision(5));
// toExponential
print((123.456).toExponential(), (123.456).toExponential(2), (0).toExponential(), (0).toExponential(2), (-0).toExponential(1), (1).toExponential());
print((1.5e-7).toExponential(), (12345).toExponential(0), (15).toExponential(0), (25).toExponential(0), (-123.456).toExponential(10), (5e-324).toExponential());
print((1.7976931348623157e308).toExponential(), (1e21).toExponential(3), (0.1).toExponential(20), (9.995).toExponential(2), (1).toExponential(100).length);
print((NaN).toExponential(-5), (-Infinity).toExponential(101), (123.456).toExponential(undefined), (123.456).toExponential(null), (123.456).toExponential(2.7));
// the ranges, and `this`
const range = [() => (1).toFixed(101), () => (1).toFixed(-1), () => (1).toFixed(Infinity), () => (NaN).toFixed(101), () => (1).toPrecision(0),
  () => (1).toPrecision(101), () => (1).toPrecision(-Infinity), () => (1).toExponential(-1), () => (1).toExponential(101), () => (1).toExponential(Infinity)];
for (let i = 0; i < range.length; i++) {
  try {
    print(range[i]());
  } catch (e) {
    print(e.name, e.message);
  }
}
const holder = { toFixed: (1).toFixed, toPrecision: (1).toPrecision, toExponential: (1).toExponential, valueOf: (1).valueOf };
const names = ["toFixed", "toPrecision", "toExponential", "valueOf"];
for (let i = 0; i < names.length; i++) {
  try {
    holder[names[i]](1);
  } catch (e) {
    print(e.name, e.message);
  }
}
const onString = { f: (1).toFixed, v: "1" };
try {
  const f = (1).toFixed;
  f(2);
} catch (e) {
  print(e.name, e.message);
}
print((1).toFixed.length, (1).toPrecision.length, (1).toExponential.length, (1).valueOf.length, (1).toString.length);
print((5).valueOf(), (-0).valueOf() === 0, 1 / (-0).valueOf(), (2.5).valueOf() + 1, typeof (1).valueOf(), true.valueOf(), typeof onString.f);
