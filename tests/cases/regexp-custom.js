// What a program can put in the RegExp machinery: its own `exec` (on an instance, on a
// subclass, on RegExp.prototype), read through RegExpExec by test / match / replace / split /
// search / matchAll; a subclass's `flags`; any object with the symbol methods, which the string
// methods hand themselves to; RegExp.prototype's symbol methods called on a plain object.
const j = (v) => JSON.stringify(v);
const log = [];
const re = /b/g;
re.exec = function (s) {
  log.push("exec@" + this.lastIndex);
  return RegExp.prototype.exec.call(this, s);
};
print(re.test("abc"), "abcb".replace(re, "X"), j("abcb".match(re)), "abcb".search(re), log.join(" "));
log.length = 0;
print(j("abcb".split(re)), log.length > 0, j([..."abcb".matchAll(re)].map((m) => m.index)));

class Upper extends RegExp {
  exec(s) {
    const m = super.exec(s);
    if (m) m[0] = m[0].toUpperCase();
    return m;
  }
}
const u = new Upper("[a-c]+", "g");
print(u instanceof Upper, u instanceof RegExp, String(u), u.flags, u.test("xab"), u.lastIndex);
u.lastIndex = 0;
print(j("xab yc".match(u)), "xab yc".replace(u, "[$&]"), Object.prototype.toString.call(u));
class NoG extends RegExp {
  get flags() {
    return "";
  }
}
// (V8's `[Symbol.replace]` reads `global` where the spec reads `flags`: only match here)
print(j("a-b-c".match(new NoG("-", "g"))), j("a-b-c".split(new NoG("-", "g"))));

// an exec whose result is a plain object, read as the spec reads it
const fake = {
  exec(s) {
    if (this.done) return null;
    this.done = true;
    return { length: 3, 0: "bc", 1: "b", 2: undefined, index: 1, groups: { g: "G" } };
  },
  flags: "",
  lastIndex: 0,
};
print(RegExp.prototype[Symbol.replace].call(fake, "abcd", "[$1|$2|$<g>|$&]"));
fake.done = false;
print(RegExp.prototype[Symbol.replace].call(fake, "abcd", (...a) => j(a)));
fake.done = false;
print(RegExp.prototype[Symbol.search].call(fake, "abcd"), j(RegExp.prototype[Symbol.match].call({ exec: () => null, flags: "" }, "x")));
const global = {
  n: 0,
  lastIndex: 0,
  flags: "g",
  exec() {
    return this.n < 3 ? { 0: "", index: this.n++, length: 1 } : null;
  },
};
print(j(RegExp.prototype[Symbol.match].call(global, "abc")), global.lastIndex, global.n);

// objects with the symbol methods
const splitter = { [Symbol.split]: (s, lim) => "split:" + s + ":" + lim };
const replacer = { [Symbol.replace]: (s, v) => "replace:" + s + ":" + v };
const matcher = { [Symbol.match]: (s) => "match:" + s, [Symbol.matchAll]: (s) => "matchAll:" + s, [Symbol.search]: (s) => "search:" + s };
print("x".split(splitter, 3), "x".replace(replacer, "y"), "x".replaceAll(replacer, "z"), "x".match(matcher), "x".search(matcher));
print(String(matcher[Symbol.matchAll]("q")), "x".matchAll({ [Symbol.matchAll]: () => 42 }));
// RegExp.prototype.exec replaced for everyone, then put back
const original = RegExp.prototype.exec;
let count = 0;
RegExp.prototype.exec = function (s) {
  count++;
  return original.call(this, s);
};
print("a,b,c".split(/,/).length, "aaa".replace(/a/g, "b"), /x/.test("x"), count > 0);
RegExp.prototype.exec = original;
count = 0;
print("a,b".split(/,/).length, count);
// the constructor makes a copy of a RegExp-like object through its properties
const like = { [Symbol.match]: true, source: "q+", flags: "g" };
print(String(new RegExp(like)), "aqqbq".replace(new RegExp(like), "-"));
