// toLowerCase / toUpperCase: Unicode's default case conversion, full mappings (a character may
// become several), the final sigma for lowercase; a lone surrogate stays as it is.
print("Hello World 123 !?".toLowerCase(), "ABC".toLowerCase(), "abc".toLowerCase(), "".toLowerCase() === "");
print("ÀÉÎÕÜ".toLowerCase(), "ÿ".toUpperCase(), "Ÿ".toLowerCase(), "µ".toUpperCase(), "ß".toUpperCase(), "ẞ".toLowerCase());
print("İ".toLowerCase().length, "İ".toLowerCase().charCodeAt(1), "ǅ".toLowerCase(), "ǅ".toUpperCase(), "ﬁ".toUpperCase(), "ŉ".toUpperCase());
print("ΑΒΓ".toLowerCase(), "𐐀".toLowerCase(), "𐐨".toUpperCase(), "Ω".toLowerCase(), "K".toLowerCase(), "Å".toLowerCase().charCodeAt(0));
// final sigma: a Σ after a cased letter and not before one, case-ignorable characters skipped
print("ΟΔΟΣ".toLowerCase(), "ΟΔΟΣ ΟΔΟΣ".toLowerCase(), "Σ".toLowerCase(), "ΑΣ.".toLowerCase(), "ΑΣ.Β".toLowerCase(), "ΑΣ'Β".toLowerCase());
print("Α.Σ".toLowerCase(), "ΑΣ1".toLowerCase(), "ΣΑ".toLowerCase(), "ΑΣΣ".toLowerCase(), "ΑΣ́".toLowerCase().charCodeAt(1));
// lone surrogates stop the context and stay
const lone = "ΑΣ\ud800Β".toLowerCase();
print(lone.length, lone.charCodeAt(1), lone.charCodeAt(2), lone.charCodeAt(3), "\udc00a".toUpperCase().charCodeAt(1), "a\ud800".toUpperCase().length);
print("I".toLowerCase(), "i".toUpperCase(), "ı".toUpperCase(), "Ǆ".toLowerCase(), "ǆ".toUpperCase(), "ꭰ".toUpperCase().charCodeAt(0));
print("Straße".toUpperCase().length, "ÉCOLE".toLowerCase(), "日本".toLowerCase(), "Ⅷ".toLowerCase(), "ⓐ".toUpperCase());
const holder = { toLowerCase: "".toLowerCase, toUpperCase: "".toUpperCase, v: 1 };
print(holder.toLowerCase(), holder.toUpperCase(), "".toLowerCase.length, "".toUpperCase.length);
try {
  const f = "".toLowerCase;
  f();
} catch (e) {
  print(e.name, e.message);
}
