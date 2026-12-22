// @jit: drive inlines onMove, fire inlines <arrow>, outer inlines middle
// Callees compiled into their callers at the sites that saw them at run time (docs/jit.md,
// "Inlined callees"): a method read off an object literal that closes over variables it reads and
// writes, two closures of one function (each its own variables), handlers called as values from
// an array, a body that calls another one inlined in turn. Then what such a site meets after it
// was compiled: another function (the call as written, then the caller compiled again with both),
// a bound function, a native, a proxy of a function, a callee replaced in the middle of a loop,
// more and fewer arguments than parameters, `this`, `arguments`, `new.target`, a closure made in
// the body, a generator and an async function, a recursion through the site.
class P {
  x: f64 = 0;
  y: f64 = 0;
  constructor(x: f64, y: f64) {
    this.x = x;
    this.y = y;
  }
}
interface Moves {
  onMove(p: P): void;
}
function tracker(scale: f64) {
  let last: f64 = 0,
    sum: f64 = 0,
    n: i32 = 0;
  return {
    onMove(p: P) {
      const d: f64 = (p.x - last) * scale;
      sum += d * d + p.y;
      last = p.x;
      n++;
    },
    report: () => `${n} ${sum} ${last}`,
  };
}
function drive(t: Moves, k: f64, moves: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < moves; i++) {
    const x: f64 = k + i * 0.5;
    t.onMove(new P(x, 1));
    s += x;
  }
  return s;
}
const a = tracker(1), b = tracker(2);
for (let r = 0; r < 4; r++) print(drive(r % 2 ? b : a, r, 30), a.report(), b.report());
// Another function at the same site: the call as written, then both compiled in.
let other: f64 = 0;
const plain = { onMove(p: P) { other += p.x * 3; } };
for (let r = 0; r < 5; r++) print(drive(r < 2 ? a : plain, r, 40), other, a.report());
// A bound function, a native, a proxy of a function, each called as the method.
const bound = { onMove: function (this: { k: number }, p: P) { other += this.k * p.x; }.bind({ k: 7 }) };
print(drive(bound as Moves, 1, 10), other);
const native = { onMove: Math.abs } as unknown as Moves;
print(drive(native, 1, 10));
const proxied = { onMove: new Proxy(plain.onMove, { apply: (f, self, args) => { other -= 1; return f.apply(self, args); } }) };
print(drive(proxied as Moves, 2, 10), other);
// The callee replaced in the middle of the loop.
const switching: Moves & { count: number } = {
  count: 0,
  onMove(p: P) {
    this.count++;
    if (this.count === 15) this.onMove = (q: P) => { other += q.x + 1000; };
  },
};
print(drive(switching, 0, 30), switching.count, other);
// Handlers called as values, from an array, closing over a counter and an object.
function fire(hs: ((x: f64) => void)[], x: f64): f64 {
  let s: f64 = 0;
  for (const h of hs) {
    h(x);
    s += x;
  }
  return s;
}
let hits: i32 = 0;
const box = { total: 0 };
const hs = [(x: f64) => { hits++; }, (x: f64) => { box.total += x; }];
for (let r = 0; r < 6; r++) print(fire(hs, r * 1.5), hits, box.total);
// A body that calls another one, inlined into it in turn.
const inner = (x: f64): f64 => x * 2 + 1;
const middle = (x: f64): f64 => inner(x) + inner(x + 1);
const viaMiddle = (x: f64) => middle(x) - 1;
function outer(f: (x: f64) => f64, n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s += f(i);
  return s;
}
for (let r = 0; r < 4; r++) print(outer(middle, 20), outer(viaMiddle, 10));
// More and fewer arguments than parameters; `this`; `arguments`; `new.target`.
function two(a: any, b: any) { return `${a}/${b}`; }
function counts() { return arguments.length; }
function target() { return new.target === undefined; }
const obj = { k: 5, get(this: { k: number }, x: number) { return this.k + x; } };
function many(n: i32): string {
  let out = "";
  for (let i: i32 = 0; i < n; i++) {
    out = `${two(i)} ${two(i, i + 1)} ${(two as any)(i, i, i)} ${(counts as any)(i, i)} ${target()} ${obj.get(i)}`;
  }
  return out;
}
for (let r = 0; r < 3; r++) print(many(5 + r));
// A closure made in the body, a generator, an async function.
const adder = (x: number) => (y: number) => x + y;
function* gen(x: number) { yield x; yield x + 1; }
async function later(x: number) { return x * 10; }
function makers(n: i32): string {
  let s = 0;
  const done: Promise<number>[] = [];
  for (let i: i32 = 0; i < n; i++) {
    s += adder(i)(1);
    for (const v of gen(i)) s += v;
    done.push(later(i));
  }
  Promise.all(done).then((vs) => print("later", vs.join(",")));
  return `${s}`;
}
for (let r = 0; r < 3; r++) print(makers(4));
// A recursion through an inlined site: the site's callee calls the function it is inlined into.
let step: (n: i32) => i32 = (n: i32) => (n > 0 ? down(n - 1) + 1 : 0);
function down(n: i32): i32 {
  let s: i32 = 0;
  for (let i: i32 = 0; i < 2; i++) s = step(n);
  return s;
}
for (let r = 0; r < 4; r++) print(down(10 + r));
