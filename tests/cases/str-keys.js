// Strings as property keys. A plain object: `o[s]` reads and writes the property named by the
// string (literal or built at run time), a number key is the property named by the number's
// string (`o[1]` is `o["1"]`), other primitives by theirs. An array: a string that is a canonical
// array index is the element, "length" is the length. A string: an index (number or canonical
// string) is a one-unit string, out of range undefined, "length" its length.
const o = {};
const k = "na" + "me";
o[k] = "first";
print(o.name, o["name"], o[k], o["na" + "me"], o[`${"n"}ame`]);
o["name"] = "second";
o.extra = 1;
o["with space"] = 2;
o[k + "2"] = 3;
print(o[k], o.extra, o["ex" + "tra"], o["with space"], o.name2, o["missing"], o["nam"]);
o[1] = "one";
o["2"] = "two";
o[1.5] = "one and a half";
o[-1] = "minus one";
print(o["1"], o[1], o[2], o["2"], o["1.5"], o[1.5], o["-1"], o[-1], o[3]);
o[true] = "t";
o[null] = "n";
o[undefined] = "u";
print(o.true, o["null"], o.undefined, o[true], o[null], o[undefined]);
o[1e21] = "big";
o[0.1 + 0.2] = "float";
print(o["1e+21"], o["0.30000000000000004"]);
// Keys beyond ASCII: Latin-1, wider, astral, a lone surrogate.
o["é"] = 10;
o["日本"] = 11;
o["😀"] = 12;
o["\uD800"] = 13;
o["\uDC00"] = 14;
print(o["é"], o["é"], o["日" + "本"], o["😀"], o["\uD800"], o["\uDC00"], o["\uD800" + "\uDC00"]);
// Literal keys, quoted and numeric, read back through any spelling.
const lit = { 1: "a", "2": "b", "x y": "c", 0.5: "d", é: "e" };
print(lit[1], lit["1"], lit[2], lit["x y"], lit[0.5], lit["0.5"], lit["é"]);
// The same computed key over and over (the string remembers its atom), and many keys.
const names = ["alpha", "beta", "gamma", "delta"];
const tally = {};
for (let i = 0; i < 4000; i++) {
  const key = names[i % 4];
  tally[key] = (tally[key] === undefined ? 0 : tally[key]) + i;
}
print(tally.alpha, tally.beta, tally.gamma, tally.delta);
const wide = {};
for (let i = 0; i < 50; i++) wide["k" + i] = i * i;
let sum = 0;
for (let i = 0; i < 50; i++) sum += wide[`k${i}`];
print(sum, wide.k7, wide["k49"]);
// Arrays.
const arr = [10, 20, 30];
const one = "1";
print(arr["0"], arr["2"], arr[one], arr["3"], arr["01"], arr["1.0"], arr["-1"], arr["length"], arr["len" + "gth"]);
print(typeof arr["push"], arr[" 1"], arr[1.5], arr[-1]);
arr["0"] = 11;
arr[one] = 21;
arr["3"] = 40;
print(arr, arr.length);
// Strings.
const s = "héllo";
const wideStr = "日本語";
print(s[0], s["1"], s[4], s[5], s["5"], s[-1], s[1.5], s["01"], s["length"], s["x"], s[one]);
print(wideStr[0], wideStr[2], wideStr[3], wideStr.length, wideStr["length"]);
let rev = "";
for (let i = s.length - 1; i >= 0; i--) rev += s[i];
print(rev);
