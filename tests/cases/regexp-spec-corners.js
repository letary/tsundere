// Corners of the spec a matcher easily gets wrong: without u, i never folds a non-ASCII
// character to an ASCII one (U+017F does not match "s", nor U+212A "k": Canonicalize), \u{61} is
// "u" repeated 61 times (Annex B), \uD83D\uDE00 in a class is two units, and a group name may hold
// a literal astral character (the pattern's units, read as a pair); with iu, [^\W] matches U+017F.
print(/\u017f/i.test("s"), /\w/i.test("\u017f"), /\u212a/i.test("k"));
print(/\u{61}/.test("a"), /\u{61}/.test("u".repeat(61)), /\u{2}/.test("uu"));
print(/[\ud83d\ude00]/.test("\ude00"), /[^\W]/iu.test("\u017f"));
let named;
try {
  named = new RegExp("(?<\u{1d49c}>x)").exec("x").groups["\u{1d49c}"];
} catch (e) {
  named = e.name;
}
print(named);
