// @engine: a match that backtracks without end is stopped with an error here (after 100 million
// backtracks); node's matcher runs it for years. A match whose backtrack stack would outgrow its
// bound (4 Mi entries) is stopped with the same error; node's matcher has a larger one.
function attempt(f) {
  try {
    return String(f());
  } catch (e) {
    return e.constructor.name + ": " + e.message;
  }
}
const bad = "a".repeat(40) + "b";
console.log(attempt(() => /(a+)+$/.test(bad)));
console.log(attempt(() => bad.replace(/(a+)+$/, "x")));
console.log(attempt(() => bad.split(/(a+)+$/).length));
// The bound is on each search: a sticky one is stopped too, a global replace stops at the first.
const sticky = /(a+)+$/y;
console.log(attempt(() => sticky.test(bad)), sticky.lastIndex);
console.log(attempt(() => ("x" + bad).replace(/x|(a+)+$/g, "-")));
// The backtrack stack: an alternation in a loop keeps one choice per iteration.
console.log(attempt(() => /^(?:(a)|b)*x/.test("a".repeat(1000000))), attempt(() => /^(?:(a)|b)*x/.test("a".repeat(100000))));
// The engine and the same expressions are fine afterwards.
console.log(/(a+)+$/.test("aaaa"), "aaaa".match(/(a|aa)+$/)[0], "x-1-y".split(/-/).join("|"), /^(?:(a)|b)*$/.test("ab".repeat(1000)));
