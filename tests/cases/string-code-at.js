// `x.charCodeAt(i)` (`StrCodeAt`, interp/strcode.rs): the unit taken in place when the receiver is
// a string, the method the realm's and the index a number that names a unit; anything else is the
// call as written. Every line is node's. The loops make `sum` and `at` compiled, and the method
// is replaced, deleted, made an accessor and put back between their calls.
function sum(s) {
  let h = 0;
  for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) | 0;
  return h;
}
function at(x, i) {
  let r;
  for (let k = 0; k < 3; k++) r = x.charCodeAt(i);
  return r;
}
const out = [];
const wide = "aя\u{1F600}z￿";
out.push(sum(""), sum("hello"), sum(wide), sum("a".repeat(300)));
// Indices: past the end, negative, fractions, NaN, infinities, -0, what converts.
for (const i of [0, 1, 4, 5, 6, -1, 1.9, -0.5, -0, NaN, Infinity, -Infinity, 4294967296, "2", null, undefined, true, { valueOf: () => 3 }, [1]]) out.push(at(wide, i));
// Receivers that are no string.
const like = { charCodeAt: (i) => "mine" + i };
out.push(at(like, 2), at(new String("xyz"), 1), at({ charCodeAt() { return this === undefined; } }, 0));
for (const bad of [5, null, undefined, {}]) {
  try {
    out.push(at(bad, 0));
  } catch (e) {
    out.push(e instanceof TypeError);
  }
}
// A receiver whose read of the method runs code: the call is the text's (the one thing that
// differs is not printed: the method is read after the argument is evaluated).
const seen = [];
const proxy = { get charCodeAt() { seen.push("read"); return () => 7; } };
out.push(proxy.charCodeAt((seen.push("arg"), 0)), seen.length);
// The prototype changes under compiled code.
const original = String.prototype.charCodeAt;
String.prototype.extra = 1;
out.push(sum("hello"), at("ab", 1));
String.prototype.charCodeAt = function (i) { return 1000 + i; };
out.push(sum("hello"), at("ab", 1));
delete String.prototype.charCodeAt;
try {
  out.push(at("ab", 1));
} catch (e) {
  out.push(e instanceof TypeError);
}
Object.defineProperty(String.prototype, "charCodeAt", { get() { return () => -1; }, configurable: true });
out.push(at("ab", 1));
delete String.prototype.charCodeAt;
String.prototype.charCodeAt = original;
delete String.prototype.extra;
out.push(sum("hello"), at("ab", 1), at(wide, 2));
console.log(out.join(" "));
