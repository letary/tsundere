// String.prototype: charCodeAt, indexOf, slice, toUpperCase, found through a string's prototype
// (dot and computed access). Positions go through ToIntegerOrInfinity; units, not code points,
// are what a string is made of (a surrogate pair is two).
const s = "Hello";
print(typeof s.slice, typeof s["indexOf"], typeof "".toUpperCase, s.slice === "x".slice, typeof s.missing);
print(s.charCodeAt(0), s.charCodeAt(4), s.charCodeAt(5), s.charCodeAt(-1), s.charCodeAt(), s.charCodeAt(1.9));
print(s.charCodeAt(0 / 0), s.charCodeAt("1"), s.charCodeAt(null), s.charCodeAt(1 / 0), s.charCodeAt(-0), s.charCodeAt(true));
print("é日😀".charCodeAt(0), "é日😀".charCodeAt(1), "é日😀".charCodeAt(2), "é日😀".charCodeAt(3), "é日😀".length);
print("".charCodeAt(0), "\u0000".charCodeAt(0), "￿".charCodeAt(0), "ÿ".charCodeAt(0));
// indexOf
print(s.indexOf("l"), s.indexOf("lo"), s.indexOf("H"), s.indexOf("h"), s.indexOf("Hello!"), s.indexOf(""));
print(s.indexOf("l", 3), s.indexOf("l", 4), s.indexOf("", 3), s.indexOf("", 9), s.indexOf("", -2), s.indexOf("o", -5));
print(s.indexOf("l", 0 / 0), s.indexOf("l", 1 / 0), s.indexOf("l", -1 / 0), s.indexOf("l", 2.9), s.indexOf("l", "3"));
print("undefined".indexOf(), "null".indexOf(null), "a1b".indexOf(1), "true".indexOf(true), "".indexOf(""), "".indexOf("a"));
print("日本語日本".indexOf("本"), "日本語日本".indexOf("本", 2), "abc日".indexOf("c日"), "é".indexOf("e"), "aéb".indexOf("éb"));
print("aaa".indexOf("aa"), "aaa".indexOf("aa", 1), "aaa".indexOf("aa", 2), "😀😀".indexOf("😀", 1));
// slice
print(s.slice(), s.slice(1), s.slice(1, 3), s.slice(-3), s.slice(-3, -1), s.slice(2, -1), s.slice(0, 100));
print(s.slice(3, 1) === "", s.slice(5) === "", s.slice(9) === "", s.slice(-9), s.slice(0, -9) === "");
print(s.slice(1.5, 3.9), s.slice(0 / 0, 2), s.slice(1, 0 / 0) === "", s.slice("1", "3"), s.slice(null, true), s.slice(undefined, 2));
print(s.slice(-1 / 0), s.slice(1 / 0) === "", s.slice(-0), "日本語".slice(1), "😀x".slice(1).length, "😀x".slice(0, 1).charCodeAt(0));
print("é日".slice(0, 1), "é日".slice(0, 1).length, "abcé".slice(0, 3), "".slice(0) === "");
// toUpperCase: the full mapping of each code point
print(s.toUpperCase(), "abc xyz 123 !?".toUpperCase(), "".toUpperCase() === "", "ABC".toUpperCase());
print("straße".toUpperCase(), "ÿ".toUpperCase(), "µ".toUpperCase(), "àéîõü".toUpperCase(), "ǆ".toUpperCase());
print("αβγ".toUpperCase(), "ﬁ".toUpperCase(), "𐐨".toUpperCase(), "ŉ".toUpperCase(), "日本".toUpperCase());
print("ß".toUpperCase().length, "\ud800x".toUpperCase().charCodeAt(0), "x\udc00".toUpperCase().length);
// chains and the results as values
const t = "  Mixed Case  ";
print(t.slice(2, -2).toUpperCase(), t.toUpperCase().indexOf("CASE"), t.slice(2).slice(0, 5).charCodeAt(0));
const parts = [];
let rest = "a,bb,ccc";
while (rest.indexOf(",") >= 0) {
  parts.push(rest.slice(0, rest.indexOf(",")));
  rest = rest.slice(rest.indexOf(",") + 1);
}
parts.push(rest);
print(parts, parts.length, parts.join("").toUpperCase());
// on other values: ToString of `this`; undefined and null are TypeErrors (V8's messages)
const holder = { slice: "".slice, indexOf: "".indexOf, toUpperCase: "".toUpperCase, charCodeAt: "".charCodeAt };
print(holder.slice(1, 7), holder.indexOf("object"), holder.toUpperCase(), holder.charCodeAt(0));
const arrHolder = [1, 2];
const slice = "".slice;
const charCodeAt = "".charCodeAt;
const indexOf = "".indexOf;
const toUpperCase = "".toUpperCase;
const fns = [() => slice(1), () => charCodeAt(0), () => indexOf("a"), () => toUpperCase()];
for (let i = 0; i < fns.length; i++) {
  try {
    fns[i]();
  } catch (e) {
    print(i, e.name, e.message);
  }
}
print(arrHolder.length, "x".length, "abc"["length"], "abc"[1], "abc"["1"]);
