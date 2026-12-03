// Rest parameters and spread: rest after fixed parameters (empty, one, many), rest as the only
// parameter, a rest parameter captured by a closure, `length` without the rest, spread in calls
// (empty arrays, strings, several spreads, mixed with plain arguments, to natives and to JS
// functions with and without rest, more arguments than parameters, fewer), method calls keep
// `this`, spread in `new` and in array literals, evaluation order, a function with a rest
// parameter called back by a native (`map`), and a large spread.
function rest(a, b, ...more) {
  return a + "|" + b + "|" + more.length + ":" + more.join();
}
print(rest(), rest(1), rest(1, 2), rest(1, 2, 3), rest(1, 2, 3, 4, 5));
function all(...xs) {
  return xs.length + ":" + xs.join();
}
print(all(), all(undefined), all(1, "two", null), rest.length, all.length);
function keep(...xs) {
  return () => xs.length;
}
print(keep(1, 2, 3)());
const xs = [1, 2, 3];
print(all(...xs), all(...[]), all(...xs, 4, ...xs), all(0, ...xs), all(..."héllo💩"));
print(rest(...xs), rest(...[1]), rest(...[1, 2, 3, 4, 5, 6]));
function two(a, b) {
  return a + "," + b;
}
print(two(...[1]), two(...[1, 2, 3]), two(...[]), two(..."ab"));
print(Math.max(...xs), Math.max(...[]), Math.min(...xs, -1));
const arr = [];
arr.push(...xs, ...xs);
print(arr.length, arr.join());
const o = {
  name: "o",
  show: function (...parts) {
    return this.name + ":" + parts.join("-");
  },
};
print(o.show(...xs), o["show"](..."ab"));
const e = new Error(...["the message"]);
print(e.message, new TypeError(...[]).message === "");
print([...xs, ...xs].length, [..."abc"].join("."), [0, ...xs, 4].join(), [...[]].length, [...[[1, 2]]][0].join());
// Arguments and spreads are evaluated left to right, each spread right after its expression.
let log = "";
function t(v) {
  log += v;
  return v;
}
all(t("a"), ...t(["b"]), t("c"), ...t("de"));
print(log);
// A native calling a function with a rest parameter.
print([1, 2].map((...args) => args.length).join(), [5].map(function (v, ...r) {
  return v + r.length;
})[0]);
// A rest parameter after a default.
function mixed(a, b = "B", ...r) {
  return a + b + r.length;
}
print(mixed(1), mixed(1, 2, 3, 4), mixed.length);
// Many arguments through a spread (past the 255 of a call instruction).
const many = [];
for (let i = 0; i < 1000; i++) many.push(i);
print(all(...many).length, Math.max(...many), rest(...many).length);
// A spread of something that is not iterable is a TypeError.
for (const bad of [undefined, null, 1]) {
  try {
    all(...bad);
  } catch (err) {
    print(err instanceof TypeError);
  }
}
// Calling a non-function with a spread is a TypeError too.
try {
  const notFn = 5;
  notFn(...xs);
} catch (err) {
  print(err instanceof TypeError);
}
