// Micro benchmarks of inlined calls (docs/language.md, "Inlined calls"): a small method's call, a
// getter that reads a field, a getter that computes, a method that calls another small one, a
// site whose guard always misses (the method replaced on the prototype: the call as written
// after a failed guard), a site of two classes where the target names one. Not one of
// bench/run.ts's programs (it prints a table of its own): `TSUN_INLINE_OWN=1 tsun-dev run
// bench/micro/inline.js` (the compiler names every call and read of a name one class declares
// itself; `TSUN_DERE=0` on the `dere` build for the interpreter), and without the switch for the
// calls as written; `node bench/micro/inline.js [filter]` for V8's numbers.
//
// Each case is a function of its own (its sites see what the case gives them) run `ROUNDS` times;
// a row is the best round in nanoseconds per operation, and the same minus the base (the loop,
// the receiver read from an array of 8 and the sum).

const now_ = typeof now === "function" ? now : () => performance.now();
const print_ = typeof print === "function" ? print : console.log;
const filter = typeof FILTER === "string" ? FILTER : typeof process !== "undefined" ? process.argv[2] : undefined;
const ROUNDS = 9;
const N = 4000000;

function best(f, arg, n) {
  let t = Infinity;
  let sum = 0;
  for (let r = 0; r < ROUNDS; r++) {
    const t0 = now_();
    sum += f(arg, n);
    t = Math.min(t, now_() - t0);
  }
  return [(t * 1e6) / n, sum];
}

class Vec {
  constructor(x, y) {
    this.x = x;
    this.y = y;
    this._x = x;
  }
  add(o) {
    return this.x + o.x;
  }
  get px() {
    return this._x;
  }
  get len() {
    return Math.sqrt(this.x * this.x + this.y * this.y);
  }
  addOne(o) {
    return this.add(o) + 1;
  }
}

// Its method replaced on the prototype: the class's own `twice` is what the compiler names, the
// prototype's is another function, so the guard misses every time.
class Miss {
  constructor(x) {
    this.x = x;
  }
  twice(o) {
    return 0;
  }
}
Miss.prototype.twice = function (o) {
  return this.x + o.x;
};

// Two classes with `area`: the compiler names the first's (`Rect`), whose instances pass, the
// other's (given by the prototype, no class member) miss.
class Rect {
  constructor(w) {
    this.x = w;
    this.h = 2;
  }
  area() {
    return this.x * this.h;
  }
}
class Sq {
  constructor(w) {
    this.x = w;
  }
}
Sq.prototype.area = function () {
  return this.x * this.x;
};

function base(xs, n) {
  let s = 0;
  const o = xs[0];
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7];
    s += v.x + o.x;
  }
  return s;
}

function method(xs, n) {
  let s = 0;
  const o = xs[0];
  for (let i = 0; i < n; i++) s += xs[i & 7].add(o);
  return s;
}

function getter(xs, n) {
  let s = 0;
  const o = xs[0];
  for (let i = 0; i < n; i++) s += xs[i & 7].px + o.x;
  return s;
}

function computing(xs, n) {
  let s = 0;
  const o = xs[0];
  for (let i = 0; i < n; i++) s += xs[i & 7].len + o.x;
  return s;
}

function nested(xs, n) {
  let s = 0;
  const o = xs[0];
  for (let i = 0; i < n; i++) s += xs[i & 7].addOne(o);
  return s;
}

function missed(xs, n) {
  let s = 0;
  const o = xs[0];
  for (let i = 0; i < n; i++) s += xs[i & 7].twice(o);
  return s;
}

function poly(xs, n) {
  let s = 0;
  const o = xs[0];
  for (let i = 0; i < n; i++) s += xs[i & 7].area() + o.x;
  return s;
}

const rows = [];
function row(name, f, arg) {
  if (filter && !name.includes(filter) && name !== "base") return;
  const [ns, sum] = best(f, arg, N);
  rows.push([name, ns, sum]);
}

const vecs = Array.from({ length: 8 }, (_, i) => new Vec(i, i + 1));
row("base", base, vecs);
row("method: return this.x + o.x", method, vecs);
row("getter: return this._x", getter, vecs);
row("getter: Math.sqrt(x*x + y*y)", computing, vecs);
row("method calling a method (nested)", nested, vecs);
row("guard always misses (call as written)", missed, Array.from({ length: 8 }, (_, i) => new Miss(i)));
row("two classes, target names one", poly, Array.from({ length: 8 }, (_, i) => (i & 1 ? new Sq(i) : new Rect(i))));

const pad = (s, n) => (s + " ".repeat(n)).slice(0, n);
const num = (x) => (x < 100 ? x.toFixed(2) : x.toFixed(0)).padStart(7);
const baseNs = rows.find((r) => r[0] === "base")[1];
print_(pad("ns per operation", 40) + "    all   - base");
let check = 0;
for (const [name, ns, sum] of rows) {
  print_(pad(name, 40) + num(ns) + (name === "base" ? "" : num(ns - baseNs)));
  check += sum;
}
print_("checksum " + check);
