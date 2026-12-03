// Reference counts across calls: objects returned through several frames, passed as arguments
// and returned, extra arguments, discarded results, closures that hold objects.
function make(i) { return { i: i, data: [i, i + 1] }; }
function wrap(o) { return { inner: o }; }
function unwrap(w) { return w.inner; }
function pass(x) { return x; }
function passTwo(x, y) { return y; }
let total = 0;
for (let i = 0; i < 20000; i++) {
  const o = unwrap(wrap(pass(make(i))));
  total += o.data[1] - o.i;
  passTwo(o, make(i));
  pass(o);
}
print(total);
// the same object through a deep chain of calls
function depth(o, n) { return n === 0 ? o : depth(o, n - 1); }
const anchor = { v: 7 };
for (let i = 0; i < 100; i++) depth(anchor, 50);
print(depth(anchor, 200).v);
// extra arguments beyond the callee's registers hold objects
function tiny() { return 1; }
let t = 0;
for (let i = 0; i < 5000; i++) t += tiny({ a: 1 }, { b: 2 }, [3], { c: { d: 4 } }, [[5]], { e: 6 });
print(t);
// missing arguments, and a result that is never used
function maybe(a, b) { return b === undefined ? { only: a } : { a: a, b: b }; }
for (let i = 0; i < 5000; i++) {
  maybe({ x: i });
  maybe({ x: i }, { y: i });
}
print(maybe(1).only, maybe(1, 2).b);
// closures holding objects, created and dropped per iteration
function holder(o) { return () => o.v; }
let h = 0;
for (let i = 0; i < 10000; i++) h += holder({ v: 1 })();
const kept = holder({ v: 5 });
print(h, kept());
// methods returning this and new objects
const builder = {
  n: 0,
  add: function (k) {
    this.n += k;
    return this;
  },
  snapshot: function () { return { n: this.n }; },
};
let snaps = 0;
for (let i = 0; i < 1000; i++) snaps += builder.add(1).add(1).snapshot().n;
print(builder.n, snaps);
