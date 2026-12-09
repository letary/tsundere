// A captured variable lives in its register until the first closure that captures it is made,
// then in a cell that closure moves it into (interp/base.rs, "Captured variables"): every later
// closure and the frame share that cell, and a variable whose closure is never made never gets
// one. Captures in a rare branch, before and after writes, in loops (one variable for all the
// closures, or one per iteration), by several closures, of parameters and `this`, across a
// generator's suspension and an `await`.
function rare(n, make) {
  let total = 0;
  for (let j = 0; j < n; j++) total += j;
  let f = null;
  if (make) f = () => (total += 1000);
  total += 1;
  if (f) f();
  return total;
}
print(rare(4, false), rare(4, true));

// Written after the capture: the closure sees the write, the frame sees the closure's.
function after() {
  let x = 1;
  const get = () => x;
  const set = (v) => {
    x = v;
  };
  x = 2;
  const a = get();
  set(3);
  return [a, x, get()].join();
}
print(after());

// One variable captured by closures made in a loop: all share it.
function shared() {
  const fs = [];
  let k = 0;
  for (let i = 0; i < 3; i++) {
    fs.push(() => ++k);
  }
  fs[0]();
  fs[2]();
  return [k, fs[1]()].join();
}
print(shared());

// Per-iteration bindings: each iteration's closures share theirs, no other.
function perIteration() {
  const gets = [];
  const incs = [];
  for (let i = 0; i < 3; i++) {
    let v = i * 10;
    gets.push(() => v);
    incs.push(() => v++);
    v += 1;
  }
  incs[1]();
  return gets.map((g) => g()).join();
}
print(perIteration());

// `for (let i ...)`: the copy into the next iteration's binding, with and without a closure made
// in the iteration before.
function loopHead() {
  const fs = [];
  for (let i = 0; i < 6; i++) {
    if (i % 2 === 0) fs.push(() => i);
  }
  return fs.map((f) => f()).join();
}
print(loopHead());

// A capture made in some iterations of a loop over one variable declared outside it.
function sometimes(n) {
  let acc = 0;
  const seen = [];
  for (let i = 0; i < n; i++) {
    acc += i;
    if (i === 2 || i === 4) seen.push(() => acc);
  }
  acc += 100;
  return seen.map((f) => f()).join() + " " + acc;
}
print(sometimes(6));

// A parameter captured, written before and after.
function param(p, q) {
  p += 1;
  const f = () => p + q;
  p *= 10;
  q = 5;
  return f();
}
print(param(1, 2));

// Typed variables: a captured number keeps working as one.
function numbers(n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += i / 2;
  const f = n > 2 ? () => s * 2 : () => -1;
  return f();
}
print(numbers(2), numbers(5));

// `this` captured by an arrow, in a method and in a derived constructor.
class A {
  constructor() {
    this.v = 1;
  }
  m(make) {
    const self = this;
    if (make) return (() => this.v + self.v)();
    return this.v;
  }
}
class B extends A {
  constructor(make) {
    const f = make ? () => this : null;
    super();
    this.w = f ? f().v + 1 : 0;
  }
}
print(new A().m(false), new A().m(true), new B(false).w, new B(true).w);

// Across a generator's suspension: the variable in its register, then in its cell.
function* gen() {
  let k = 0;
  yield k;
  const inc = () => ++k;
  yield k;
  inc();
  yield k;
  k += 10;
  yield inc();
}
print([...gen()].join());

// Across an await.
async function later() {
  let x = 1;
  await null;
  const g = () => x;
  await null;
  x = 5;
  return g();
}
later().then((v) => print("async", v));

// Two closures made from one register, the second after a write through the first.
function twoClosures() {
  let s = "a";
  const add = (t) => (s += t);
  add("b");
  const read = () => s;
  add("c");
  return read() + s;
}
print(twoClosures());

// Many calls: the closure made in one of them only, its variable's value kept by it.
const kept = [];
function keep(i) {
  let v = i;
  v *= 2;
  if (i % 100 === 0) kept.push(() => v);
  return v;
}
let sum = 0;
for (let i = 0; i < 1000; i++) sum += keep(i);
print(sum, kept.length, kept.map((f) => f()).join());
