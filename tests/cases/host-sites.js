// @env: TSUN_HOST=1
// One call site, many callees: a site the interpreter made `CallH` (a native callee) meets typed
// host functions of other signatures, natives of the builtins, host functions as methods (`this`
// passed, and not read), JS functions, bound functions and what is no function, and a global
// reassigned between calls; a site that met a JS function stays the generic call. Under node
// (--bless) `host` is a model of tsun-dev's (TSUN_HOST=1) in JS: the expected output.
const host = globalThis.host ?? {
  sum4: (id, x, y, z) => (+id >>> 0) + Math.fround(+x) + Math.fround(+y) + Math.fround(+z),
  mul: (a, b) => +a * +b,
  neg: (x) => -x,
  not: (b) => !b,
  text: (a, b) => `${+a >>> 0}:${!!b}`,
};
// V8 names the callee's expression where the engine has its value: "is not a function" alone.
const show = (f) => {
  try {
    return String(f());
  } catch (e) {
    return `${e.name}: ${/is not a function$/.test(e.message) ? "not a function" : e.message}`;
  }
};
// A site of 4 arguments, and its method form.
const call4 = (f) => show(() => f(-1, 2.5, 0.25, 3));
const obj = { f: null, k: 10 };
const meth4 = (f) => {
  obj.f = f;
  return show(() => obj.f(-1, 2.5, 0.25, 3));
};
function plus4(a, b, c, d) {
  return [a, b, c, d].join("+") + (this === undefined ? "" : " this.k=" + this.k);
}
const bound = plus4.bind({ k: 5 }, 100);
const callees = [host.sum4, host.mul, host.sum4, host.neg, host.text, Math.max, Array.of, String, host.not, plus4, host.sum4, bound, 7, undefined, host.mul];
for (const f of callees) print(call4(f), "|", meth4(f));
// Each site anew: a JS function first, then host functions (the site never was `CallH`).
const call4b = (f) => show(() => f(-1, 2.5, 0.25, 3));
for (const f of [plus4, host.sum4, host.mul, Math.min, host.sum4]) print(call4b(f));
// A global the host function is read through, reassigned between calls of one site.
globalThis.g = host.sum4;
const viaGlobal = () => show(() => g(1, 2, 3, 4));
const seq = [];
for (const v of [host.sum4, host.sum4, host.mul, (a, b) => a - b, Math.max, host.sum4, null, host.neg]) {
  globalThis.g = v;
  seq.push(viaGlobal());
}
print(seq.join(" ; "));
delete globalThis.g;
print(viaGlobal());
// `call`, `apply` and a spread call of a host function: the generic paths.
print(host.mul.call({}, 3, 4), host.mul.apply(null, [5, 6]), host.sum4(...[1, 2, 3, 4]), Reflect.apply(host.neg, undefined, [8]));
// A host function as a callback of a builtin, and as a getter.
print([1, 2, 3].map(host.neg).join(","), [3, 1, 2].sort((a, b) => host.mul(a - b, 1)).join(","));
const o2 = {};
Object.defineProperty(o2, "n", { get: () => host.mul(6, 7) });
print(o2.n, o2.n);
// The same site in a loop with the callee changing every turn.
let acc = "";
for (let i = 0; i < 8; i++) acc += call4([host.sum4, host.mul, plus4, host.neg][i % 4]) + " ";
print(acc);
// A function's `length` and `name` are what they were.
print(host.sum4.length, host.sum4.name, host.mul.length, host.text.name, typeof host.neg);
