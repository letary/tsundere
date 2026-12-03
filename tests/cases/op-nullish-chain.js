// `??` versus `||`, and optional chaining: member, index and call forms, method calls keeping
// `this`, a nullish link short-circuiting the whole rest of the chain (calls, arguments and keys
// with side effects do not run), a chain inside parentheses ending there, a chain as a condition,
// as an operand and assigned to a variable it reads, and `??` with side effects on the right.
const values = [0, "", false, null, undefined, 0 / 0, "x", 1];
print(values.map((v) => "" + (v ?? "D")).join());
print(values.map((v) => "" + (v || "D")).join());
let log = "";
function t(v) {
  log += "t";
  return v;
}
const kept = 5 ?? t(1);
const taken = null ?? t(2);
print(kept, taken, log);
log = "";
const o = {
  a: { b: { c: 1 } },
  n: null,
  f: function (x) {
    return this === o ? "this ok " + x : "wrong this";
  },
  arr: [10, 20],
  get: function () {
    return o.a;
  },
};
print(o?.a?.b?.c, o.n?.b, o.n?.b.c.d, o.missing?.x.y, o.a?.["b"].c, o.arr?.[1], o.arr?.[5]);
print(o.f?.(1), o?.f(2), o.nothing?.(t("arg")), o.n?.f(t("arg2")), log === "");
const nul = null;
const und = undefined;
print(nul?.x, und?.x, nul?.[t("key")], und?.(t("arg")), nul?.a.b.c(t("deep")), log === "");
print(o.get?.().b.c, o.get().b?.c, o?.get?.()?.b?.c);
// A chain in parentheses ends there: reading or calling past it throws.
try {
  print((nul?.a).b);
} catch (e) {
  print(e instanceof TypeError);
}
try {
  (o.n?.f)();
} catch (e) {
  print(e instanceof TypeError);
}
print((o?.f)(3));
// A chain as a condition, in arithmetic, in a template, assigned to a variable it reads.
let r = o;
r = r?.a?.b;
print(r.c, o.n?.x ? "yes" : "no", (o.arr?.[0] ?? 0) + 1, `${o.n?.x}`);
let cnt = 0;
const counted = { get: function () {
  cnt++;
  return null;
} };
print(counted.get()?.x, cnt);
// ?? with a call on the right, and nested.
let calls = 0;
function dflt() {
  calls++;
  return "dflt";
}
print(null ?? dflt(), 0 ?? dflt(), undefined ?? null ?? dflt(), calls);
// Optional calls with spread arguments.
function sum(...xs) {
  let s = 0;
  for (const x of xs) s += x;
  return s;
}
const maybe = { sum };
print(maybe.sum?.(...[1, 2, 3]), maybe.none?.(...[1, 2]), sum?.(...[4]));
