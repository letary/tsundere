// Equality and order of strings of equal content made different ways: narrow and wide sources,
// short ones (compared inline) and long ones (past 16 bytes), strings that have been used as
// keys and strings that have not.
const viaWide = "Āété".slice(1);
const viaCode = String.fromCharCode(0xe9, 0x74, 0xe9);
const viaCase = "ÉTÉ".toLowerCase();
const viaJoin = ["é", "t", "é"].join("");
const literal = "été";
const all = [viaWide, viaCode, viaCase, viaJoin, literal];
print(all.every((s) => s === literal), all.every((s) => s.length === 3), all.every((s) => !(s < literal) && !(s > literal)));

// A wide string and a narrow one never share a unit above 255, so they differ in content.
print("Ā" === "ÿ\u0001"[0], "xĀ".slice(0, 1) === "x", "xĀ".slice(0, 1) + "y" === "xy");

// Long strings: equal, different at the first, a middle or the last unit, different lengths.
const long = "abcdefghijklmnopqrstuvwxyz0123456789";
const long2 = "abcdefghijklmnopqrstuvwxyz" + "0123456789";
print(long === long2, long === long2.slice(0, -1) + "8", long === "A" + long.slice(1), long === long.slice(0, 17) + "_" + long.slice(18));
print(long === long + "", long + "!" === long2 + "!", long.slice(0, 16) === long2.slice(0, 16), long.slice(0, 17) === long2.slice(0, 17));
const wlong = "Ā" + long;
const wlong2 = "Ā" + long2;
print(wlong === wlong2, wlong === wlong2.slice(0, -1) + "x", wlong < wlong2 + "a", wlong2.slice(1) === long);

// Lengths 0..20 against a copy and against a one-unit change at every position.
let lengths = "";
for (let n = 0; n <= 20; n++) {
  const a = long.slice(0, n);
  const b = long2.slice(0, n);
  let differs = true;
  for (let i = 0; i < n; i++) {
    const c = a.slice(0, i) + "#" + a.slice(i + 1);
    if (c === a || !(c < a) || c > a) differs = false;
  }
  lengths += a === b && differs ? "y" : "n";
}
print(lengths);

// Order: by code unit, a prefix first; Latin-1 against wide; long strings.
print("a" < "b", "ab" < "abc", "" < "a", "Z" < "a", "é" > "z", "Ā" > "é", "abc" < "abd", "abd" > "abc");
print(long < long + "a", long + "a" > long, (long + "a" < long + "b"), long.slice(0, 20) + "z" > long, "Āa" < "Āb");
const sorted = ["Ā", "b", "é", "B", "", "ab", "a", "éĀ", long, "a\u0000"].sort();
print(sorted.map((s) => s.length + ":" + (s.length ? s.charCodeAt(s.length - 1) : -1)).join(" "));

// Keys: a string that is a key (it knows its atom) against one that is not, same and different.
const o = { alpha: 1, beta: 2 };
const k1 = "alp" + "ha";
const k2 = ["al", "pha"].join("");
print(o[k1], k1 === k2, k1 === "alpha", k2 === "beta", o[k2], k1 === k2, k2 !== "alphb");
const k3 = "be" + "ta";
print(o[k3], k1 === k3, k3 === "beta", o[k1] + o[k3]);
