// Case with i. Without u / v, Canonicalize is toUppercase, kept only when it is one unit and never
// from a non-ASCII character to an ASCII one (ß stays ß, ſ never matches s, K never k); with u / v
// it is simple case folding (ß and ẞ, ſ and s, K and k, Ω and ω are one). A class with i matches
// any character of the same case as one of its own; \w, \b with iu count ſ and K as word
// characters; back references compare by case; v folds the operands of a set operation first.
const show = (c) => (c.length === 1 && c.charCodeAt(0) < 128 ? c : [...c].map((x) => "U+" + x.codePointAt(0).toString(16)).join(" "));
const esc = (c) => [...c].map((x) => "\\u{" + x.codePointAt(0).toString(16) + "}").join("");
const pairs = [
  ["\u017f", "s"], ["s", "\u017f"], ["\u017f", "S"], ["\u212a", "k"], ["K", "\u212a"], ["\u00df", "\u1e9e"], ["\u1e9e", "\u00df"],
  ["\u03c3", "\u03c2"], ["\u03c2", "\u03a3"], ["\u0130", "i"], ["\u0131", "I"], ["\u0131", "i"], ["\u01c5", "\u01c4"], ["\u01c5", "\u01c6"],
  ["\u1f80", "\u1f88"], ["\u0345", "\u03b9"], ["\u0390", "\u1fd3"], ["\u00b5", "\u03bc"], ["\u13a0", "\uab70"], ["\u2126", "\u03c9"],
  ["\u{10400}", "\u{10428}"], ["\u00e9", "\u00c9"], ["\u00ff", "\u0178"], ["\u0149", "\u02bcN"], ["\u03d0", "\u03b2"], ["\u1e9b", "\u1e61"],
];
for (const [a, b] of pairs) {
  const row = [];
  for (const f of ["i", "iu", "iv"]) {
    const lit = new RegExp("^" + (f === "i" ? a : esc(a)) + "$", f).test(b) ? 1 : 0;
    const cls = new RegExp("^[" + (f === "i" ? a : esc(a)) + "]$", f).test(b) ? 1 : 0;
    row.push(f + ":" + lit + cls);
  }
  print(show(a), show(b), row.join(" "));
}
const t = (re, s) => (re.test(s) ? 1 : 0);
print(t(/[a-z]/i, "\u212a"), t(/[a-z]/iu, "\u212a"), t(/[^a-z]/iu, "\u017f"), t(/[^a-z]/i, "\u017f"), t(/[A-Z]/iu, "\u017f"), t(/[k-l]/iv, "\u212a"));
print(t(/\w/i, "\u212a"), t(/\w/iu, "\u212a"), t(/\W/iu, "\u212a"), t(/[^\W]/iu, "\u212a"), t(/[\W]/iu, "s"), t(/\W/iv, "S"), t(/\b/iu, "\u017f"), t(/\b/i, "\u017f"));
print(t(/\p{Lu}/iu, "a"), t(/\P{Lu}/iu, "A"), t(/\P{Lu}/iv, "A"), t(/\P{Lu}/iv, "a"), t(/[^\p{Lu}]/iv, "a"), t(/\p{Ll}/iv, "\u212a"), t(/[\p{Ll}&&[a-z]]/iv, "\u212a"));
print(t(/[\w--\d]/iv, "\u017f"), t(/[\w--[a-z]]/iv, "A"), t(/[[a-z]&&[^aeiou]]/iv, "E"), t(/[[a-z]&&[^aeiou]]/iv, "B"), t(/[\q{ss|k}]/iv, "\u017f\u017f"), t(/[\u00df]/iv, "\u1e9e"));
print(t(/(a)\1/i, "aA"), t(/(\u017f)\1/i, "\u017fs"), t(/(\u017f)\1/iu, "\u017fS"), t(/(\u{10400})\1/iu, "\u{10400}\u{10428}"), t(/(\u{10400})\1/i, "\u{10400}\u{10428}"));
print(t(/(?<=(\u00df))\1/iu, "\u00df\u1e9e"), t(/(?i:k)/u, "K"), t(/(?i:\u017f)/, "s"), t(/(?-i:a)/i, "A"), t(/(?i:(a)\1)/, "aA"), t(/a(?i:b)c/, "aBc"));
print("\u017fS\u212aK".replace(/s/giu, "x"), "\u017fS\u212aK".replace(/s/gi, "x"), "\u1e9e\u00df".replace(/\u00df/giu, "x"), "\u03a3\u03c3\u03c2".match(/\u03c3/gi).length);
