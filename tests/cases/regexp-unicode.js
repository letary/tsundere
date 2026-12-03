// Unicode: without u a surrogate pair is two characters, with u (or v) one; positions are UTF-16
// code units either way; a lastIndex inside a pair starts at the pair with u; an empty match
// steps over a whole pair with u; Latin-1 and wide subjects agree (a string is stored a byte per
// unit until a unit above 255 appears); case folding beyond ASCII; property escapes; the v flag.
const j = (v) => JSON.stringify(v);
const e = "a\u{1F600}b";
print(e.length, j(e.match(/./g).length), e.match(/./gu).length, /^.$/.test("\u{1F600}"), /^.$/u.test("\u{1F600}"));
print(e.search(/b/), e.search(/b/u), /\u{1F600}/u.exec(e).index, /\uD83D/.exec(e).index, /\uD83D/u.exec(e), /[\u{1F600}]/u.test(e));
print(j("x\u{1F600}y".split(/(?:)/u)), "x\u{1F600}y".split(/(?:)/).length, j("\u{1F600}\u{1F600}".replace(/(?:)/gu, "-")), "\u{1F600}".replace(/(?:)/g, "-").length);
print(j([..."a\u{1F600}".matchAll(/(?:)/gu)].map((m) => m.index)), j([..."a\u{1F600}".matchAll(/(?:)/g)].map((m) => m.index)));
const pair = /\uDC00|./gu;
pair.lastIndex = 1;
const pm = pair.exec("𐀀x");
print(pm.index, pm[0].length, pair.lastIndex);
const half = /\uDC00/g;
half.lastIndex = 1;
print(half.exec("𐀀x").index, half.lastIndex);
const sticky = /./yu;
sticky.lastIndex = 1;
print(sticky.exec("𐀀x").index, sticky.lastIndex);
print(/^[^x]$/.test("\u{1F600}"), /^[^x]$/u.test("\u{1F600}"), /😀/.test("\u{1F600}"), /\u{1F600}/.test("\u{1F600}"), /\u{1F600}/.test("u".repeat(1600)));

// Latin-1 and wide subjects
const latin = "café crème brûlée";
const wide = latin + " ā";
print(j(latin.match(/\w+/g)), j(latin.match(/[à-ÿ]+/g)), latin.replace(/é/g, "E"), latin.search(/rè/));
print(j(wide.match(/[à-ÿ]+/g)), wide.replace(/é/g, "E"), wide.search(/rè/), wide.split(/\s/).length, /ā$/.test(wide));
print(j("ÿþ".split(/(þ)/)), "été".replace(/(é)/g, "[$1]"), "ÉTÉ".toLowerCase().match(/é/g).length);

// case folding
print(/é/i.test("É"), /σ/i.test("Σ"), /σ/i.test("ς"), /σ/iu.test("ς"), /k/iu.test("K"), /k/i.test("K"));
print(/ſ/iu.test("s"), /[a-z]/i.test("K"), /\w/iu.test("ſ"), /ß/i.test("SS"), /à/i.test("À"));
// property escapes and the v flag
print(/\p{L}+/u.exec("123été!")[0], /\p{Lu}/u.test("a"), /\P{Lu}/u.test("a"), /\p{Script=Greek}/u.test("α"), /^\p{Emoji}$/u.test("\u{1F600}"));
print(/[\p{L}--[a-z]]/v.test("a"), /[\p{L}--[a-z]]/v.test("A"), /[[a-z]&&[aeiou]]/v.exec("xyzoa")[0], /^\p{RGI_Emoji}$/v.test("\u{1F600}"));
print(/\u{61}/u.test("a"), /[\u{1F600}-\u{1F64F}]/u.test("\u{1F610}"));
// wide subject, many matches
const w = "āb".repeat(500);
print(w.replace(/b/g, "").length, w.match(/ā/g).length, w.split(/b/).length, w.search(/bāb$/));
