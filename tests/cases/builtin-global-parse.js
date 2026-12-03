// parseInt: white space and one sign skipped, the radix through ToInt32 (0: 10, or 16 after a
// "0x" prefix, which radix 16 also accepts), digits up to the first that is not one; NaN when
// there is none, -0 for "-0". parseFloat: the longest prefix that is a decimal literal
// (Infinity included; no "0x", no numeric separators). isNaN / isFinite convert with ToNumber.
print(parseInt("42"), parseInt("  -42px"), parseInt("+7"), parseInt("0x1F"), parseInt("-0XfF"), parseInt("0x"), parseInt(""), parseInt("  "));
print(parseInt("1e3"), parseInt("0.0000005"), parseInt(0.0000005), parseInt(1e21), parseInt(" \n\t 12"), parseInt(" 15"), parseInt("--1"), parseInt("+-1"));
print(parseInt("101", 2), parseInt("z", 36), parseInt("Z", 36), parseInt("10", 37), parseInt("10", 1), parseInt("10", 0), parseInt("10", -1), parseInt("10", 2.9));
print(parseInt("0x10", 16), parseInt("0x10", 10), parseInt("0x10", 8), parseInt("12", 4294967306), parseInt("12", "8"), parseInt("12", null), parseInt("12", NaN));
print(parseInt("0b11"), parseInt("0o17"), parseInt("08"), parseInt("0012"), parseInt("Infinity"), parseInt("NaN"), parseInt(null), parseInt(undefined), parseInt(true));
print(1 / parseInt("-0"), 1 / parseInt("0"), 1 / parseInt("-0x0"), 1 / parseInt("-000"), parseInt("-"), parseInt("0x-1"), parseInt("1_000"), parseInt("٣"));
print(parseInt("9007199254740993"), parseInt("123456789012345678901234567890"), parseInt("1".repeat(400)), parseInt("ffffffffffffffffff", 16), parseInt("zzzzzzzzzzzzzz", 36));
print(parseInt("10000000000000000000000000000000000000000000000000001", 2), parseInt("777777777777777777777", 8), parseInt("22222222222222222222222222222222222222", 3));
// parseFloat
print(parseFloat("3.14"), parseFloat("  -3.14abc"), parseFloat(".5"), parseFloat("5."), parseFloat("-.5e-3x"), parseFloat("1e"), parseFloat("1e+"), parseFloat("1E3"));
print(parseFloat("e5"), parseFloat("."), parseFloat(""), parseFloat("Infinity"), parseFloat("-Infinityx"), parseFloat("+Infinity"), parseFloat("infinity"), parseFloat("0x10"));
print(1 / parseFloat("-0"), parseFloat("1_000"), parseFloat("1e400"), parseFloat("1e-400"), parseFloat("2e-324"), parseFloat("3e-324"), parseFloat("0.1e1.5"), parseFloat("--1"));
print(parseFloat(null), parseFloat(undefined), parseFloat(true), parseFloat(1e21), parseFloat([" 2.5", 3]), parseFloat(" 1.5"), parseFloat("1.7976931348623159e308"));
// isNaN, isFinite
print(isNaN(NaN), isNaN("x"), isNaN(""), isNaN(" "), isNaN("12"), isNaN(undefined), isNaN(null), isNaN(true), isNaN("0x1g"), isNaN());
print(isFinite(1), isFinite("1e3"), isFinite(Infinity), isFinite("Infinity"), isFinite(NaN), isFinite(""), isFinite(null), isFinite(undefined), isFinite());
print(parseInt.length, parseFloat.length, isNaN.length, isFinite.length, parseInt.name, typeof parseFloat);
// what parsing is for: numbers out of text
const fields = ["width: 120px", "opacity: .75", "rotate: -45deg", "color: #ff8800", "scale: 1.5e1x"];
for (let i = 0; i < fields.length; i++) {
  const value = fields[i].slice(fields[i].indexOf(":") + 1).trim();
  const n = value.startsWith("#") ? parseInt(value.slice(1), 16) : parseFloat(value);
  print(fields[i].slice(0, fields[i].indexOf(":")), n, isNaN(n) ? "-" : n.toString(16));
}
