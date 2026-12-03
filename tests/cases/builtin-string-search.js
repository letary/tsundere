// String.prototype.includes, startsWith, endsWith, lastIndexOf: ToString of the search value,
// positions clamped to the string; the empty string occurs everywhere it fits.
const s = "abcabc";
print(s.includes("b"), s.includes("ca"), s.includes("x"), s.includes(""), s.includes("abcabcd"), "".includes(""), "".includes("a"));
print(s.includes("a", 1), s.includes("a", 4), s.includes("c", 6), s.includes("", 6), s.includes("", 99), s.includes("a", -9));
print(s.includes("a", NaN), s.includes("c", Infinity), s.includes("a", -Infinity), s.includes("b", 1.9), s.includes("b", "5"));
print("undefined".includes(), "null".includes(null), "a1b".includes(1), "true".includes(true), "é日😀".includes("😀"), "é日😀".includes("\ude00"));
// startsWith
print(s.startsWith("abc"), s.startsWith("bc"), s.startsWith(""), s.startsWith("abcabc"), s.startsWith("abcabcx"), "".startsWith(""));
print(s.startsWith("bc", 1), s.startsWith("a", 3), s.startsWith("c", 5), s.startsWith("", 6), s.startsWith("c", 6), s.startsWith("a", -1));
print(s.startsWith("a", NaN), s.startsWith("", Infinity), s.startsWith("b", 1.5), s.startsWith("ab", "3"), "😀x".startsWith("\ud83d"));
// endsWith: the second argument is where the match must end
print(s.endsWith("bc"), s.endsWith("ab"), s.endsWith(""), s.endsWith("abcabc"), s.endsWith("xabcabc"), "".endsWith(""));
print(s.endsWith("ab", 2), s.endsWith("a", 1), s.endsWith("a", 0), s.endsWith("", 0), s.endsWith("c", 99), s.endsWith("a", -5));
print(s.endsWith("c", NaN), s.endsWith("", NaN), s.endsWith("c", Infinity), s.endsWith("ab", 2.9), s.endsWith("b", undefined), "x😀".endsWith("\ude00"));
// lastIndexOf: from the end, or at or before the position (NaN: the end)
print(s.lastIndexOf("a"), s.lastIndexOf("bc"), s.lastIndexOf("x"), s.lastIndexOf(""), s.lastIndexOf("abcabc"), s.lastIndexOf("abcabcd"));
print(s.lastIndexOf("a", 2), s.lastIndexOf("a", 3), s.lastIndexOf("a", 0), s.lastIndexOf("c", 0), s.lastIndexOf("", 2), s.lastIndexOf("", 99));
print(s.lastIndexOf("a", -5), s.lastIndexOf("b", -5), s.lastIndexOf("a", NaN), s.lastIndexOf("a", Infinity), s.lastIndexOf("a", -Infinity), s.lastIndexOf("c", 4.9));
print(s.lastIndexOf("a", undefined), s.lastIndexOf("a", null), s.lastIndexOf("a", "2"), "".lastIndexOf(""), "".lastIndexOf("a"), "aaa".lastIndexOf("aa"));
print("日本語日本".lastIndexOf("本"), "😀😀".lastIndexOf("😀"), "😀😀".lastIndexOf("\ude00"), "abc".lastIndexOf("c", 1));
// lengths, other receivers, and `this` undefined
print("".includes.length, "".startsWith.length, "".endsWith.length, "".lastIndexOf.length, "".indexOf.length);
const holder = { includes: "".includes, startsWith: "".startsWith, endsWith: "".endsWith, lastIndexOf: "".lastIndexOf };
print(holder.includes("object"), holder.startsWith("[obj"), holder.endsWith("Object]"), holder.lastIndexOf("o"));
const names = ["includes", "startsWith", "endsWith", "lastIndexOf"];
for (let i = 0; i < names.length; i++) {
  const f = holder[names[i]];
  try {
    f("a");
  } catch (e) {
    print(e.name, e.message);
  }
}
