// The global `eval` is a function as in JS (a value to pass around, test and compare), which
// gives back anything that is no string. A string would be code compiled at run time, which the
// engine refuses (the skip-marked `builtin-global-eval-text`).
print(typeof eval, eval.length, eval.name, Object.getPrototypeOf(eval) === Function.prototype);
print(eval(1), eval(undefined), eval(null), eval(true));
const o = {};
print(eval(o) === o, globalThis.eval === eval, Object.hasOwn(eval, "prototype"));
try {
  new eval();
} catch (e) {
  print(e.constructor.name);
}
try {
  Promise.all.call(eval, []);
} catch (e) {
  print("not a constructor:", e.constructor.name);
}
