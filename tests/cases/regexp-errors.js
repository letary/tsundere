// Errors: a pattern the matcher rejects is a SyntaxError when the constructor runs (a literal
// too: it compiles to the constructor's call), with V8's prefix (the reason is the engine's
// words); bad flags (V8's message); the TypeErrors of methods on the wrong receiver, of a
// program's exec returning neither an object nor null, of matchAll / replaceAll without g, and
// of a regular expression where startsWith / endsWith / includes take a string.
const name = (f) => {
  try {
    f();
    return "ok";
  } catch (e) {
    return e.name;
  }
};
const message = (f) => {
  try {
    f();
    return "ok";
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
const prefix = (f) => {
  try {
    f();
    return "ok";
  } catch (e) {
    return e.name + ": " + e.message.split(": ").slice(0, 2).join(": ");
  }
};
print(prefix(() => new RegExp("(")), prefix(() => new RegExp("a)", "g")), prefix(() => new RegExp("[b-a]")), prefix(() => RegExp("a**")));
print(name(() => new RegExp("(?<n>a)(?<n>b)")), name(() => new RegExp("\\p{Nope}", "u")), name(() => new RegExp("\\k<x>(?<y>.)")), name(() => new RegExp("a{2,1}")));
print(name(() => new RegExp("\\", "")), name(() => new RegExp("[", "")), name(() => new RegExp("x", "u")), name(() => new RegExp("{", "u")));
print(message(() => new RegExp("a", "gg")), message(() => new RegExp("a", "z")), message(() => new RegExp("a", "uv")), message(() => RegExp("a", "G")));
function literalInLoop(n) {
  const out = [];
  for (let i = 0; i < n; i++) {
    try {
      out.push(new RegExp(i % 2 ? "ok" : "(bad").source);
    } catch (e) {
      out.push(e.name);
    }
  }
  return out.join(",");
}
print(literalInLoop(4));

const methods = [
  () => RegExp.prototype.exec.call({}, "a"),
  () => RegExp.prototype.exec.call("a", "a"),
  () => RegExp.prototype.test.call(1, "a"),
  () => RegExp.prototype.toString.call(1),
  () => RegExp.prototype[Symbol.replace].call(1, "a", "b"),
  () => RegExp.prototype[Symbol.split].call(null, "a"),
  () => RegExp.prototype[Symbol.match].call(true, "a"),
  () => RegExp.prototype[Symbol.search].call(undefined, "a"),
  () => RegExp.prototype[Symbol.matchAll].call(2, "a"),
  () => RegExp.prototype.compile.call({}, "a"),
];
for (const f of methods) print(message(f));
// the accessors: undefined (source "(?:)") on RegExp.prototype itself, a TypeError on another
// object that inherits them; toString on any object reads its properties
function Fake() {}
Fake.prototype = RegExp.prototype;
const fake = new Fake();
for (const g of ["global", "source", "flags", "sticky", "hasIndices", "unicodeSets"]) {
  print(g, message(() => RegExp.prototype[g]), message(() => fake[g]));
}
print(String(RegExp.prototype.toString.call({ source: "s", flags: "f" })), String(RegExp.prototype.toString.call({})));
print(name(() => { const r = /x/; r.global = true; }), /x/.global);
const badExec = /a/;
badExec.exec = () => 5;
print(message(() => badExec.test("a")), message(() => "a".replace(badExec, "b")), message(() => "a".match(badExec)));
badExec.exec = 7;
print(message(() => badExec.test("a")), message(() => RegExp.prototype.test.call({ exec: 1 }, "a")));
print(message(() => "abc".matchAll(/b/)), message(() => "abc".replaceAll(/b/, "x")), message(() => "abc".matchAll({ [Symbol.match]: true, flags: null })));
print(message(() => "abc".startsWith(/a/)), message(() => "abc".endsWith(/c/)), message(() => "abc".includes(/b/)), "/a/".startsWith({ [Symbol.match]: false, toString() { return "/a"; } }));
print(name(() => "a".split({ [Symbol.split]: 1 })), name(() => "a".replace({ [Symbol.replace]: "x" }, "")), name(() => "a".search({ [Symbol.search]: {} })));
print(name(() => String.prototype.match.call(null, /a/)), name(() => String.prototype.replace.call(undefined, /a/, "")), name(() => "".matchAll.call(null)));
// a frozen-in-place error from inside a replacement function is not swallowed
print(message(() => "aaa".replace(/a/g, (m, i) => { if (i === 1) throw new RangeError("stop at " + i); return m; })));
