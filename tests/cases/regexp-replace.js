// replace with a regular expression: the $ patterns ($1..$99 with the two-digit fallback, $0 and
// out-of-range numbers literal, $<name>, $&, $`, $', $$), a replacement function's arguments
// (match, captures, position, string, groups when there are named groups), its result through
// ToString, all matches found before the first call, an exception passing through.
print("abc".replace(/(b)/, "[$1|$01|$11|$2|$9|$99|$0|$00|$]"), "abc".replace(/b/, "[$1|$<x>]"));
print("abcdefghijkl".replace(/(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)/, "$11-$10-$1-$111-$011-$12"));
print("abc".replace(/(?<x>b)/, "[$<x>][$<y>][$<x][$<>]"), "abc".replace(/(?<x>b)?c/, "[$<x>]"), "ac".replace(/a(?<x>b)?/, "[$<x>|$1]"));
print("aXbXc".replace(/X/g, "<$`|$'|$&>"), "x".replace(/x/, "$'$`$&"), "abc".replace(/b/, "$$$&$$"), "abc".replace(/$/, "[$`]"));
print("2+2=4".replace(/(\d)\+(\d)/, "$2+$1"), "aaa".replace(/a/g, "$&$&"), "tel: 5551234".replace(/(\d{3})(\d{4})/, "$1-$2"));

const calls = [];
const r = "a1b22c".replace(/(\d)(\d)?/g, function (m, p1, p2, offset, string) {
  calls.push([m, p1, String(p2), offset, string, arguments.length].join(","));
  return "<" + m + ">";
});
print(r, calls.join(" | "));
const named = [];
print("2024-03".replace(/(?<y>\d+)-(?<m>\d+)/, (...a) => {
  named.push(a.length, a[3], a[4], JSON.stringify(a[5]));
  return a[5].m + "/" + a[5].y;
}), named.join(" "));
print("abc".replace(/b/g, () => 1), "abc".replace(/b/, () => null), "abc".replace(/b/, () => undefined), "abc".replace(/b/, () => ({ toString() { return "T"; } })));
print("abc".replace(/b/, () => "$&"), "abc".replace(/b/, "$&".repeat(2)), "a.b".replace(/\./g, "$$"));
// the matches are all found first: the function sees lastIndex 0 already
const re = /\w/g;
const seen = [];
print("ab".replace(re, (m) => (seen.push(re.lastIndex), m.toUpperCase())), seen.join());
// a function that throws, and one that matches with the same regex
try {
  "abc".replace(/b/, () => {
    throw new Error("boom");
  });
} catch (e) {
  print(e.name, e.message);
}
const inner = /x/g;
print("xax".replace(inner, () => "abxyx".replace(inner, "-")), inner.lastIndex);
// replaceValue converted once, before the search
let conversions = 0;
const value = { toString() { conversions++; return "#"; } };
print("aaa".replace(/a/g, value), conversions);
// non-global replaceAll is an error; replaceAll with a global regex is replace
try {
  "aa".replaceAll(/a/, "b");
} catch (e) {
  print(e.name, e.message);
}
print("aa".replaceAll(/a/g, (m, i) => i), "a.a".replaceAll(/\./g, "$&$&"));
// long inputs
const long = "ab".repeat(2000);
print(long.replace(/b/g, "").length, long.replace(/(a)(b)/g, "$2$1").slice(0, 6), long.replace(/a/g, (m, i) => (i % 1000 === 0 ? "!" : "")).length);
