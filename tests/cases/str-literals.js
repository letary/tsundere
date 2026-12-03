// String literals: both quotes, the escapes, Latin-1 and wider characters, an astral character
// (two UTF-16 units: its length is 2), lone surrogates (print writes U+FFFD, as node does), and
// equality between literals and strings built at run time.
print('single', "double", 'it\'s', "say \"hi\"", "back\\slash", "");
print("tab\there", "line\nbreak", "cr-less\r".length, "nul\0".length, "\v\f\b".length);
print("\x41\x62", "C\u{44}", "\u{1F600}", "été", "caf\xe9");
print("a\
b", "a\
b".length);
const latin = "naïve café ÿ";
const cyr = "привет";
const cjk = "日本語";
const astral = "😀";
const mixed = "a😀b";
print(latin, latin.length, cyr, cyr.length, cjk, cjk.length);
print(astral, astral.length, mixed, mixed.length, "\u{10FFFF}".length);
print(cyr[0], cyr[5], cjk[1], mixed[0], mixed[3], latin[2], latin[11]);
// A surrogate pair split by indexing: each half is a lone surrogate; joined again it is the
// character.
print(astral[0], astral[1], astral[0] + astral[1] === astral, (astral[0] + astral[1]).length);
const lone = "\uD800";
print(lone.length, lone === "\uD800", lone === "\uDC00", lone + "\uDE00" === "\u{10200}");
// Literals and built strings compare by contents.
const built = "hel" + "lo";
print(built === "hello", "hello" === built, built !== "hello", built === "hell", "" === "");
print("é" === "é", "é" === "é", "日" + "本" + "語" === cjk, cjk + latin === "日本語" + latin);
print(typeof "", "".length, "x".length, "  ".length);
