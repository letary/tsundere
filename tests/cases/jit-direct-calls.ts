// @jit: typedCalls, fibTyped, isEven, isOdd, recurse, replaced, selfReplace, dot, len, tmix
// Calls compiled code makes itself (a direct call: the callee's compiled code entered from the
// caller's, on a frame above its registers): typed functions through their slots (`CallT`), their
// own recursion and a mutual one, untyped functions through a local, a module const, a property,
// a method of a class with typed fields; a callee replaced between calls (the site's guard misses), arities
// that differ from the parameters (the VM's call), `this` as a call and as a method call, and the
// callees a direct call never enters (natives, bound functions, generators, async functions,
// constructors called plainly). The `jit-all` executors compile the untyped callees too.
function t0(): f64 {
  return 1.5;
}
function t2(a: f64, b: f64): f64 {
  return a * 2 + b;
}
function ti(a: i32, b: i32): i32 {
  return i32(a * 3 + b);
}
function tmix(s: string, x: f64, o: { v: number }): f64 {
  return f64(s.length) + x + f64(o.v);
}
function typedCalls(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    s = s + t0() + t2(f64(i), 0.25) + ti(i, 1) + tmix("ab" + i, 0.5, { v: i });
  }
  return s;
}
print(typedCalls(0), typedCalls(5), typedCalls(100));
function fibTyped(n: i32): i32 {
  if (n < 2) return n;
  return i32(fibTyped(i32(n - 1)) + fibTyped(i32(n - 2)));
}
function isEven(n: i32): boolean {
  return n === 0 ? true : isOdd(i32(n - 1));
}
function isOdd(n: i32): boolean {
  return n === 0 ? false : isEven(i32(n - 1));
}
function recurse(n: i32): number {
  return fibTyped(n) + (isEven(n) ? 1000 : 2000);
}
print(recurse(0), recurse(1), recurse(10), recurse(20), isOdd(301));
function u2(a, b) {
  return a + b;
}
const g3 = (a, b, c) => a * b - c;
const api = {
  k: 10,
  f(a, b) {
    return this.k + a - b;
  },
};
class P {
  x: f64 = 0;
  y: f64 = 0;
  constructor(x: number, y: number) {
    this.x = x;
    this.y = y;
  }
  dot(o: P): f64 {
    return this.x * o.x + this.y * o.y;
  }
  len(): f64 {
    return Math.sqrt(this.dot(this));
  }
}
function untypedCalls(n: i32): number {
  const f = u2;
  const p = new P(3, 4);
  let s = 0;
  for (let i: i32 = 0; i < n; i++) {
    s = s + f(i, 1) + g3(i, 2, 1) + api.f(i, 3) + p.len() + p.dot(new P(i, 1)) + f("x", i).length;
  }
  return s;
}
print(untypedCalls(0), untypedCalls(3), untypedCalls(50));
// The callee a site sees changes: a module binding reassigned, a property replaced, a closure made
// anew each time, a native in place of a JS function, and back.
let target = (x) => x + 1;
const swaps = { m(x) { return x * 2; } };
function replaced(n: i32): string {
  const out: string[] = [];
  for (let i: i32 = 0; i < n; i++) {
    if (i === 3) target = (x) => x - 1;
    if (i === 5) target = Math.abs;
    if (i === 7) target = function (x) { return [x, this]; };
    if (i === 4) swaps.m = (x) => x * 3;
    if (i === 6) delete (swaps as any).m;
    const adder = ((k) => (x) => x + k)(i);
    const m = typeof swaps.m === "function" ? swaps.m(i) : "none";
    out.push(String(target(-i)) + "/" + m + "/" + adder(100));
  }
  return out.join(" ");
}
print(replaced(10));
// Arguments that are not the parameters: fewer (undefined, defaults), more (dropped), a rest.
function three(a, b, c) {
  return [a, b, c].map(String).join(",");
}
function withDefault(a, b = 5) {
  return a + b;
}
function rest(a, ...more) {
  return a + ":" + more.length;
}
function arities(n: i32): string {
  let s = "";
  for (let i: i32 = 0; i < n; i++) {
    s += three(i) + " " + three(i, 1, 2, 3, 4) + " " + withDefault(i) + " " + withDefault(i, undefined) + " " + withDefault(i, 1) + " " + rest(i) + " " + rest(i, 1, 2) + "|";
  }
  return s;
}
print(arities(3));
// `this`: undefined in a plain call, the receiver in a method call, a getter's object.
function whoAmI() {
  return this === undefined ? "undefined" : typeof this;
}
const holder = { whoAmI, inner: { whoAmI } };
function receivers(n: i32): string {
  const parts: string[] = [];
  const g = holder.whoAmI;
  for (let i: i32 = 0; i < n; i++) {
    parts.push(whoAmI() + " " + holder.whoAmI() + " " + holder.inner.whoAmI() + " " + g());
  }
  return parts.join(" | ");
}
print(receivers(2));
// Callees no direct call enters: natives, bound functions, a generator, an async function, a class
// constructor called without `new`, a proxy of a function.
function* gen(k) {
  yield k;
  yield k + 1;
}
async function later(k) {
  return k * 2;
}
class C {
  v = 1;
}
const bound = u2.bind(null, 100);
const proxied = new Proxy(u2, { apply: (t, self, args) => "proxy " + t(...args) });
function others(n: i32): string {
  let s = "";
  for (let i: i32 = 0; i < n; i++) {
    const it = gen(i);
    s += [...it].join("+") + " " + Math.max(i, 2) + " " + bound(i) + " " + proxied(i, 1) + " " + String(later(i) instanceof Promise);
    try {
      (C as any)(i);
    } catch (e) {
      s += " " + (e as Error).name;
    }
    s += ";";
  }
  return s;
}
print(others(2));
// A function that replaces its own module binding while it runs, and one that a call replaces.
let selfish = function (k) {
  selfish = null as any;
  return k + 1;
};
function selfReplace(n: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < n; i++) {
    if (selfish === null) selfish = function (k) { return k * 10; };
    s += selfish(i);
  }
  return s;
}
print(selfReplace(5));
// Values through direct calls: objects, arrays, strings in and out, counted right (the stats
// executors check the balance).
function pair(a, b) {
  return [a, b];
}
function first(xs) {
  return xs[0];
}
function viaArrays(n: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < n; i++) {
    const p = pair({ v: i }, "s" + i);
    s += first(p).v + p[1].length + first([i, i]) ;
  }
  return s;
}
print(viaArrays(0), viaArrays(20));
