// The String constructor called as a function (ToString), String.fromCharCode (ToUint16 of
// each argument), String.fromCodePoint (a RangeError for anything but an integer up to
// U+10FFFF), localeCompare (code unit order: the cases here are ones where a collation agrees),
// toString / valueOf (a string `this` only), isWellFormed / toWellFormed.
print(String(), String(12), String(-0), String(1e21), String(0.1), String(true), String(null), String(undefined), String("s"));
print(String([1, [2, 3]]), String({}), String(NaN), String(-Infinity), String("a", "b"), typeof String(5));
print(typeof String, String.name, String.length, typeof String.prototype, String.prototype.slice === "".slice, String.fromCharCode.name);
// fromCharCode
print(String.fromCharCode(), String.fromCharCode(72, 105), String.fromCharCode(65.9), String.fromCharCode(-1).charCodeAt(0), String.fromCharCode(65536 + 66));
print(String.fromCharCode("67"), String.fromCharCode(NaN).charCodeAt(0), String.fromCharCode(Infinity).charCodeAt(0), String.fromCharCode(0xd83d, 0xde00) === "😀");
print(String.fromCharCode(0xd800).length, String.fromCharCode(233, 26085).length, String.fromCharCode(4294967361), String.fromCharCode.length);
// fromCodePoint
print(String.fromCodePoint(), String.fromCodePoint(72, 105), String.fromCodePoint(0x1f600) === "😀", String.fromCodePoint(0x10ffff).length, String.fromCodePoint(-0).charCodeAt(0));
print(String.fromCodePoint("65"), String.fromCodePoint(0xd800).charCodeAt(0), String.fromCodePoint(233, 0x1d11e, 97).length, String.fromCodePoint.length);
const bad = [-1, 1.5, "x", 0x110000, Infinity, -Infinity, NaN, 1e21, undefined];
for (let i = 0; i < bad.length; i++) {
  try {
    String.fromCodePoint(65, bad[i]);
  } catch (e) {
    print(e.name, e.message);
  }
}
// localeCompare
print("a".localeCompare("b"), "b".localeCompare("a"), "a".localeCompare("a"), "a".localeCompare("ab"), "ab".localeCompare("a"), "".localeCompare(""));
print("apple".localeCompare("apricot"), "Zebra".localeCompare("Apple"), "10".localeCompare("9"), "x".localeCompare(), "null".localeCompare(null));
print("".localeCompare.length);
// toString and valueOf: only a string `this`
print("abc".toString(), "abc".valueOf(), "".toString() === "", "x".toString.length, "x".valueOf.length);
const holder = { toString: "".toString, valueOf: "".valueOf };
const other = { isWellFormed: "".isWellFormed };
const fns = [() => holder.toString(), () => holder.valueOf(), () => { const f = "".toString; return f(); }];
for (let i = 0; i < fns.length; i++) {
  try {
    fns[i]();
  } catch (e) {
    print(e.name, e.message);
  }
}
// isWellFormed / toWellFormed: lone surrogates, replaced by U+FFFD
print("abc".isWellFormed(), "😀".isWellFormed(), "\ud800".isWellFormed(), "\udc00".isWellFormed(), "a\ud800b".isWellFormed(), "".isWellFormed());
print("\udc00\ud800".isWellFormed(), "𐀀\ud800".isWellFormed(), "😀😀".isWellFormed(), other.isWellFormed());
const w = "a\ud800b\udc00😀\udc00\ud800".toWellFormed();
const codes = [];
for (let i = 0; i < w.length; i++) codes.push(w.charCodeAt(i).toString(16));
print(codes.join(" "), "ok".toWellFormed(), "".toWellFormed() === "", "".isWellFormed.length, "".toWellFormed.length);
