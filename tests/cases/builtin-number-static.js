// Number called as a function (ToNumber; +0 without an argument), Number.isInteger /
// isSafeInteger / isFinite / isNaN (no conversion: anything but a number is false), the
// constants, Number.parseFloat / parseInt (the global functions' behaviour).
print(Number(), Number(""), Number(" 12 "), Number("0x1f"), Number("0b101"), Number("0o17"), Number("1e3"), Number("1_000"), Number("12px"));
print(Number(true), Number(false), Number(null), Number(undefined), Number("Infinity"), Number("-Infinity"), Number("infinity"), Number(-0) === 0);
print(1 / Number("-0"), Number("\n 42 \t"), Number(".5"), Number("5."), Number("."), Number("+-1"));
print(typeof Number, Number.name, Number.length, typeof Number.prototype, Number.prototype.toFixed === (5).toFixed, (5).toFixed === (6).toFixed);
// the predicates
const vals = [0, -0, 1, 1.5, -2, Math.pow(2, 53) - 1, Math.pow(2, 53), -(Math.pow(2, 53) - 1), 1e300, NaN, Infinity, -Infinity, "5", true, null, undefined, [1], 5e-324];
let line = "";
for (let i = 0; i < vals.length; i++) {
  const v = vals[i];
  line += (Number.isInteger(v) ? "I" : "-") + (Number.isSafeInteger(v) ? "S" : "-") + (Number.isFinite(v) ? "F" : "-") + (Number.isNaN(v) ? "N" : "-") + " ";
}
print(line);
print(Number.isInteger(), Number.isNaN(), Number.isFinite("1"), Number.isNaN("NaN"), isNaN("NaN"), isFinite("1"), Number.isInteger(5.0000000000000001));
print(Number.isInteger.length, Number.isSafeInteger.length, Number.isFinite.length, Number.isNaN.length, Number.parseFloat.length, Number.parseInt.length);
// constants
print(Number.MAX_SAFE_INTEGER, Number.MIN_SAFE_INTEGER, Number.EPSILON, Number.MAX_VALUE, Number.MIN_VALUE);
print(Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY, Number.NaN, Number.EPSILON === Math.pow(2, -52), Number.MIN_VALUE / 2, Number.MAX_VALUE * 2);
print(Number.MAX_SAFE_INTEGER + 2, Number.MAX_SAFE_INTEGER + 1 === Number.MAX_SAFE_INTEGER + 2, 1 + Number.EPSILON > 1, 1 + Number.EPSILON / 2 > 1);
// Number.parseFloat and Number.parseInt
print(Number.parseFloat("3.14abc"), Number.parseInt("42px"), Number.parseInt("ff", 16), Number.parseFloat(".5e1"), Number.parseInt("  -0x10"));
// a property of a primitive number reaches Number.prototype
print(typeof (1).toFixed, typeof (1.5).toPrecision, (7).missing, typeof NaN.toString, Infinity.toString(), (2).toString(2));
