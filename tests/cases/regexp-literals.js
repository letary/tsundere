// Regular expression literals and the RegExp constructor: each evaluation of a literal is a new
// object; the flags and their accessors; `source` as a literal would show it; `toString`;
// `lastIndex` an own, non-enumerable, writable property; the constructor with and without
// `new`, from a RegExp (its source, and its flags unless others are given) and from an object
// that only looks like one (IsRegExp: `Symbol.match`).
const r = /ab+c/gi;
print(r, typeof r, r instanceof RegExp, Object.prototype.toString.call(r), String(r));
print(r.source, r.flags, r.global, r.ignoreCase, r.multiline, r.dotAll, r.unicode, r.unicodeSets, r.sticky, r.hasIndices);
print(/x/dgimsuy.flags, /x/v.flags, /x/ymg.flags, /x/.flags === "", /x/v.unicodeSets, /x/v.unicode);
print(r.lastIndex, Object.keys(r).length, JSON.stringify(r), r.hasOwnProperty("lastIndex"), r.hasOwnProperty("source"));
const seen = [];
for (let i = 0; i < 3; i++) seen.push(/k/g);
print(seen[0] === seen[1], seen[1] === seen[2], seen[0].source === seen[1].source);
seen[0].lastIndex = 5;
print(seen[0].lastIndex, seen[1].lastIndex);

// source: `/` escaped outside classes, line terminators escaped, the empty pattern
const sources = ["a/b", "[/]", "\\/", "[\\]/]/", "\n", "a\\\nb", " x", "", "\\\\/", "[]/", "(?:/)"];
print(sources.map((p) => new RegExp(p).source).join(" | "));
print(String(new RegExp("")), String(new RegExp("/", "g")), /[/]/.source, /a\/b/.source, String(/\//));
print(RegExp.prototype.source, RegExp.prototype.flags === "", RegExp.prototype.global, String(RegExp.prototype));

// the constructor
print(RegExp("a+", "g"), new RegExp("a+"), RegExp(), new RegExp(undefined, undefined), RegExp(null), RegExp(12, "m"));
const g = /q/g;
print(RegExp(g) === g, new RegExp(g) === g, RegExp(g, "g") === g, RegExp(g, "i").flags, new RegExp(g).flags, new RegExp(g, "y").source);
g.lastIndex = 3;
print(new RegExp(g).lastIndex, RegExp.length, RegExp.name, RegExp.prototype.constructor === RegExp);
const like = { [Symbol.match]: true, source: "z+", flags: "m", constructor: RegExp };
print(RegExp(like) === like, String(new RegExp(like)), String(RegExp(like, "y")));
const notLike = { [Symbol.match]: false, toString() { return "w"; } };
print(String(new RegExp(notLike)), String(new RegExp({ toString() { return "[0-9]"; } }, "g")));
const flagsObj = { toString() { return "gi"; } };
print(new RegExp("x", flagsObj).flags);

// the flags getters on other receivers, and lastIndex as a value
const re = /a/y;
re.lastIndex = "7";
print(re.lastIndex, typeof re.lastIndex);
re.lastIndex = 0;
print(Object.prototype.toString.call(RegExp.prototype), typeof RegExp.prototype.exec, RegExp.prototype.exec.name, RegExp.prototype.test.length);
print(RegExp.prototype[Symbol.replace].name, RegExp.prototype[Symbol.split].length, typeof RegExp.prototype[Symbol.matchAll]);
print(typeof Symbol.match, String(Symbol.split), Symbol.replace.description, String(Symbol.matchAll), String(Symbol.search));

// a literal in an expression, in a template, as an argument
const s = `${/a/}-${/b/g.flags}`;
print(s, [/x/, /y/].map(String).join(","), ((re) => re.test("y"))(/y/));
// compile (Annex B): the object starts over
const c = /a/g;
c.lastIndex = 2;
print(c.compile("b+", "i") === c, String(c), c.lastIndex, c.test("xBB"));
print(String(c.compile(/q/m)), c.multiline);
