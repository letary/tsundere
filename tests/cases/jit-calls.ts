// @jit: callAll, deep, makeAll, guarded, norm
// Calls from compiled code: to compiled and interpreted functions, natives, bound functions,
// accessors, generators, constructors (a class with typed fields, a class with fields, a derived class, a
// native one); exceptions thrown in a callee and caught in the compiled caller, outside it, and in
// a callee's own handler; a recursion through compiled code deep enough to leave the native stack
// to the interpreter; the Math functions compiled code computes itself, with every edge case of
// their results and with a callee that is not the builtin (`mathEdges` is mostly untyped: the
// `jit-all` executors run it compiled).
function interp(x: number) {
  return x * 2;
}
function typedOne(x: f64): number {
  return x + 0.5;
}
const obj = {
  k: 3,
  get twice() {
    return this.k * 2;
  },
  set twice(v: number) {
    this.k = v / 2;
  },
  m(a: number, b: number) {
    return a - b + this.k;
  },
};
function* gen(n: number) {
  for (let i = 0; i < n; i++) yield i;
}
function callAll(n: i32): number {
  let s = 0;
  // Typed work enough for the planner to compile a function that calls two interpreted ones in
  // its loop (`plan::interpreted_calls`).
  let t: f64 = 0;
  const bound = interp.bind(null);
  for (let i: i32 = 0; i < n; i++) {
    t = t * 0.5 + i * 0.25 - t / 3 + 1;
    s += f64(interp(i)) + typedOne(f64(s)) * 0 + f64(obj.m(i, 1)) + f64(bound(1)) + f64(obj.twice);
    obj.twice = i;
    s += f64(Math.max(i, 2)) + f64([...gen(3)].length) + f64(parseInt("12", 10));
  }
  return s + t * 0;
}
print(callAll(4), obj.k);
function thrower(x: number) {
  if (x === 2) throw new TypeError("two");
  if (x === 3) {
    try {
      null!.x;
    } catch {
      return -1;
    }
  }
  return x;
}
function guarded(n: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < n; i++) {
    try {
      s += f64(thrower(i));
    } catch (e) {
      s += 100;
    }
    try {
      JSON.parse(i === 1 ? "{" : "1");
    } catch (e) {
      s += 1000;
    }
  }
  return s;
}
print(guarded(5));
try {
  (function outer(n: i32): number {
    let s = 0;
    for (let i: i32 = 0; i < n; i++) s += f64(thrower(i));
    return s;
  })(4);
} catch (e) {
  print("caught outside", (e as Error).message);
}
function deep(n: i32): number {
  if (n === 0) return 0;
  return deep(i32(n - 1)) + 1;
}
print(deep(10), deep(5000));
class P {
  x: f64 = 0;
  y: f64 = 0;
  constructor(x: number, y: number) {
    this.x = x;
    this.y = y;
  }
}
class F {
  a = 1;
  b: number;
  constructor(b: number) {
    this.b = b;
  }
}
class G extends F {
  c: number;
  constructor(b: number) {
    super(b);
    this.c = b * 2;
  }
}
function makeAll(n: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < n; i++) {
    const p = new P(i, 1);
    const g = new G(i);
    const d = new Date(i * 1000);
    const m = new Map([[i, i]]);
    s += p.x + p.y + f64(g.a + g.b + g.c) + f64(d.getTime() / 1000) + f64(m.get(i));
  }
  return s;
}
print(makeAll(3));
function norm(xs: f64[]): number {
  let s = 0;
  for (let i: i32 = 0; i < xs.length; i++) s += xs[i] * xs[i];
  return Math.sqrt(s) + Math.abs(-s) + Math.floor(s / 3) + Math.ceil(s / 3);
}
print(norm([3, 4] as f64[]), norm([] as f64[]));
function mathEdges(xs: any[]): string {
  const out: string[] = [];
  for (let i: i32 = 0; i < xs.length; i++) {
    const x = xs[i];
    const r = [Math.sqrt(x), Math.abs(x), Math.floor(x), Math.ceil(x), Math.trunc(x), Math.round(x), Math.sign(x),
      Math.min(x, 0), Math.max(x, 0), Math.min(0, x), Math.max(-0, x), Math.sin(x), Math.cos(x)];
    out.push(r.map((v) => (Object.is(v, -0) ? "-0" : String(v))).join(" "));
  }
  return out.join(" | ");
}
print(mathEdges([4, -0, 0, -2.5, 2.5, -0.5, 0.49999999999999994, NaN, Infinity, -Infinity, "9", true, null, undefined, 1e300]));
const realSqrt = Math.sqrt;
(Math as any).sqrt = (x: number) => x * 100;
print(norm([3, 4] as f64[]));
(Math as any).sqrt = realSqrt;
print(norm([3, 4] as f64[]), mathEdges([{ valueOf: () => 16 }]));
