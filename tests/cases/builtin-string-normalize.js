// String.prototype.normalize: the four forms (as code points), a lone surrogate kept as it is,
// the form argument checked.
const samples = ["e\u0301", "\u00e9", "\u1e9b\u0323", "\ufb01", "\u2460", "Å", "\uac00", "\u1100\u1161", "a\u0328\u0301", "\u0041\u030a\u0301", "x\ud800\u0301y", "\udc00\u0301", "ﬃ½²", "\u{1D15E}", "\u0958", ""];
for (const s of samples) {
  const out = ["NFC", "NFD", "NFKC", "NFKD"].map((f) => [...s.normalize(f)].map((c) => c.codePointAt(0).toString(16)).join(" "));
  console.log(JSON.stringify(s), out.join(" | "), s.normalize() === s.normalize("NFC"));
}
console.log("abc".normalize("NFKD") === "abc", "é".normalize() === "é");
for (const f of ["nfc", "NFC ", null, 1]) { try { "a".normalize(f); console.log("ok"); } catch (e) { console.log(e.name, e.message); } }
try { String.prototype.normalize.call(null); } catch (e) { console.log(e.name); }
console.log(String.prototype.normalize.length, String.prototype.normalize.name);
