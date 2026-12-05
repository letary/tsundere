// @jit: twice, fibT, caller, polyCaller, maker, Box
// Compiled at the first call, or at the second (docs/jit.md, "What is compiled, and when"): a
// function with a loop at its first call, any other at its second. While the JIT waits, a
// closure's code counts the calls (`vmj::lazy_entry`); the call that compiles the function runs
// its compiled code. Closures made before that take the code at their next call; a compiled
// caller's call site calls a callee not compiled yet through the VM and enters its code directly
// once it has some (one callee, and several); a recursion is compiled in the middle; the first
// compiled call throws; a constructor, an accessor and a generator wait too; a function the
// planner refuses when asked stays interpreted.
const check = (f: () => any) => {
  try {
    return String(f());
  } catch (e: any) {
    return e.name + ": " + e.message;
  }
};
function twice(x: f64): f64 {
  if (x > 100) throw new RangeError("big " + x);
  return x * 2 + 0.5;
}
print(twice(1), twice(2), twice(3), check(() => twice(200)), twice(4));
// Compiled at the call that throws.
function thrower(x: f64): f64 {
  if (x > 1) throw new TypeError("thrower " + x);
  return x * 3 + 0.25;
}
print(thrower(1), check(() => thrower(5)), check(() => thrower(6)), thrower(0));
// A recursion with no loop: compiled at its second call, its outer frames interpreted.
function fibT(n: i32): i32 {
  return n < 2 ? n : i32(fibT(i32(n - 1)) + fibT(i32(n - 2)));
}
print(fibT(20));
// Closures of one function made before it is compiled, each called after.
function maker(k: f64): (x: f64) => f64 {
  return (x: f64): f64 => x * k + 1.5;
}
const fs: ((x: f64) => f64)[] = [];
for (let i = 0; i < 4; i++) fs.push(maker(i));
let made = 0;
for (let r = 0; r < 3; r++) for (let i = 0; i < fs.length; i++) made += fs[i](r);
print(made);
// A compiled caller (a loop: compiled at once) whose callees wait: one site, one callee; one site,
// several (a method of three classes, each compiled at its second call).
function callee(x: f64): f64 {
  return x * x - 1;
}
function caller(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s = s + callee(i) * 0.5;
  return s;
}
print(caller(10), caller(3));
class P1 {
  g(x: f64): f64 {
    return x + 1;
  }
}
class P2 {
  g(x: f64): f64 {
    return x * 3;
  }
}
class P3 {
  g(x: f64): f64 {
    return x - 7;
  }
}
function polyCaller(xs: any[], n: i32): f64 {
  let s: f64 = 0;
  for (let r: i32 = 0; r < n; r++) for (let i: i32 = 0; i < xs.length; i++) s = s + f64(xs[i].g(r));
  return s;
}
print(polyCaller([new P1(), new P2(), new P3()], 5), polyCaller([new P3(), new P1()], 2));
// A constructor and a getter that wait, called from compiled code.
class Box {
  v: number;
  constructor(v: number) {
    const k: f64 = f64(v);
    this.v = k * 2;
  }
  get typedGetter(): number {
    const v: f64 = f64(this.v);
    return v + 0.5;
  }
}
function boxes(n: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < n; i++) s += new Box(i).typedGetter;
  return s;
}
print(boxes(6));
// A generator that waits; a function the planner refuses when it is asked (its typed share is
// under a tenth): it stays interpreted, its closures' code none.
function* gen(n: number) {
  const k: i32 = i32(n * 2);
  yield k;
  yield k + 1;
}
print([...gen(1)].join(","), [...gen(2)].join(","), [...gen(3)].join(","));
function mostlyUntyped(o: any): string {
  const k: f64 = f64(o.a);
  return [o.a, o.b, o.c, String(o.d), JSON.stringify(o), Object.keys(o).length, typeof o.e, o.f ?? "none", k].join("|");
}
const o = { a: 1, b: "two", c: [3], d: null, e: undefined, f: 0 };
print(mostlyUntyped(o), mostlyUntyped(o), mostlyUntyped(o));
