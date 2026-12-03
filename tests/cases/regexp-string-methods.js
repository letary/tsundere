// The string methods with a regular expression: match (the exec result without g, every match's
// text with g, null for none), matchAll (an iterator of exec results; g required), search (the
// index, lastIndex left alone), split (captures spliced in, the limit counting them), replace
// and replaceAll; a string argument still works as before, and match / search / matchAll make a
// RegExp of it.
const j = (v) => JSON.stringify(v);
const s = "The rain in SPAIN stays mainly in the plain";
print(j(s.match(/ain/g)), j(s.match(/ain/gi)), j(s.match(/xyz/g)), j([...s.match(/(r)(ain)/)]), s.match(/ain/).index);
print(j("a.b*c".match(".")), j("a.b*c".match("\\*")), j([..."12x".match(12)]), j("x".match()), j("x".match(undefined)));
const it = "a1b22c333".matchAll(/(\d)(\d*)/g);
print(Object.prototype.toString.call(it), typeof it.next, it[Symbol.iterator]() === it);
for (const m of it) print(m[0], m[1], j(m[2]), m.index, m.input.length);
print(j(it.next()), j([..."aXbX".matchAll("X")].map((m) => m.index)), j([..."zz".matchAll(/q/g)]));
const live = /o/g;
live.lastIndex = 3;
const fromHere = [..."foo boo".matchAll(live)].map((m) => m.index);
print(j(fromHere), live.lastIndex);

print(s.search(/SPAIN/), s.search(/spain/i), s.search(/zzz/), "a.b".search("."), "abc".search(), "x".search(/x/g));
const keep = /a/g;
keep.lastIndex = 2;
print("bab".search(keep), keep.lastIndex);

print(j("a1b22c333d".split(/\d+/)), j("a1b22c".split(/(\d+)/)), j("a, b ,c".split(/\s*,\s*/)), j("abc".split(/(?:)/)));
print(j("a1b2c3".split(/\d/, 2)), j("a1b2c3".split(/(\d)/, 4)), j("abc".split(/b/, 0)), j("".split(/x/)), j("".split(/(?:)/)));
print(j("one  two three".split(/ +/)), j("x".split(/(x)/)), j("ab".split(/a*?/)), j("ab".split(/a*/)), j("test".split(/(t)?/)));
print(j("A<B>bold</B>and<CODE>coded</CODE>".split(/<(\/)?([^<>]+)>/)));
print(j("a-b_c".split(/[-_]/)), j("a-b".split("-")), j("abc".split("")), j("a,b".split(",", 1)));

print("a-b-c".replace(/-/, "+"), "a-b-c".replace(/-/g, "+"), "a-b-c".replaceAll(/-/g, "+"), "a-b-c".replaceAll("-", "+"));
print("John Smith".replace(/(\w+)\s(\w+)/, "$2, $1"), "aaa".replace(/a*?/g, "-"), "abc".replace(/x/g, "y"), "".replace(/^/, "start"));
print("x-y".replace(/(?<a>\w)-(?<b>\w)/, "$<b>-$<a>"), "price: 10".replace(/\d+/, (n) => n * 2), "ab".replace(/(?:)/g, "|"));
const r = /o/g;
r.lastIndex = 4;
print("foo".replace(r, "0"), r.lastIndex);
const yr = /o/y;
print("foo".replace(yr, "0"), yr.lastIndex, "foo".replace(yr, "0"), yr.lastIndex);
yr.lastIndex = 1;
print("foo".replace(yr, "0"), yr.lastIndex);
print("camelCaseString".replace(/[A-Z]/g, (c) => "_" + c.toLowerCase()), "  trim  me ".replace(/^\s+|\s+$/g, ""));
print("<a href='x'>".replace(/[<>&']/g, (c) => ({ "<": "&lt;", ">": "&gt;", "&": "&amp;", "'": "&#39;" })[c]));
