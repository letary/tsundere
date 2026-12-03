// Sticky (y): a match only where lastIndex is, never one further on; lastIndex moves to its end,
// or to 0 when there is none; ^ without m only at 0, with m at a line start; with g, replace and
// match stop at the first gap; split, search and matchAll with y; a sticky tokenizer on a Latin-1
// string and on a wide one.
const j = (v) => JSON.stringify(v);
const re = /a+/y;
const s = "aab aaa";
const out = [];
for (const at of [0, 1, 2, 3, 4, 7, 8, -1, 1.5, "4"]) {
  re.lastIndex = at;
  const m = re.exec(s);
  out.push(m ? m.index + ":" + m[0] + ":" + re.lastIndex : "null:" + re.lastIndex);
}
print(out.join(" "));
// No scan ahead: a sticky search that fails at lastIndex finds nothing, a match further on too.
const far = /b/y;
print(far.test("aab"), far.lastIndex);
far.lastIndex = 2;
print(far.test("aab"), far.lastIndex);
const alts = /x|ab/y;
alts.lastIndex = 1;
print(alts.test("aab"), alts.lastIndex, alts.test("aab"), alts.lastIndex);
// ^ with y.
const caret = /^x/y;
caret.lastIndex = 1;
print(caret.test("xx"), caret.lastIndex);
print(caret.test("xx"), caret.lastIndex);
const line = /^x/my;
line.lastIndex = 2;
print(line.test("a\nx"), line.lastIndex);
// g and y: replace and match stop at the first gap.
print("aaxaa".replace(/a/gy, "-"), j("aaxaa".match(/a/gy)), "xaa".replace(/a/gy, "-"), j("xaa".match(/a/gy)));
print(j("a,b,,c".split(/,/y)), "xxab".search(/ab/y), "abxx".search(/ab/y), j([..."aab".matchAll(/a/gy)].map((m) => m.index)));
// An empty match with y and g steps on, then stops where nothing matches.
print(j("ab".match(/(?:)/gy)), "ab".replace(/x*/gy, "-"));
// A tokenizer: one sticky expression run along the string.
function tokens(src) {
  const t = /\s*(?:(\d+)|([A-Za-z_à-ÿĀ-ſ]\w*)|(\S))/y;
  const r = [];
  let m;
  while (t.lastIndex < src.length && (m = t.exec(src))) r.push(m[1] ? "n" + m[1] : m[2] ? "w" + m[2] : "p" + m[3]);
  return r.join(",") + "|" + t.lastIndex;
}
print(tokens("let x = 42;"), tokens("let été = 42 ;"), tokens("let ā = 42;"));
// Alternatives with groups, sticky in a loop: the groups of each match and lastIndex after it.
const alt = /(a)|(b)|(c)/y;
const seen = [];
let mm;
while ((mm = alt.exec("abcab!"))) seen.push(mm.slice(1).map((x) => x ?? "-").join("") + "@" + alt.lastIndex);
print(seen.join(" "), alt.lastIndex);
// A sticky search with u at a lastIndex inside a surrogate pair starts at the pair.
const pair = /./uy;
pair.lastIndex = 1;
const pm = pair.exec("\u{1F600}x");
print(pm && pm.index, pm && pm[0].length, pair.lastIndex);
