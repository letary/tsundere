// Micro benchmarks of named writes (`x.name = v`) by the form their site takes: an own data slot
// of one shape (`SetPropOwn`) and of several (`SetPropPoly`), an inherited setter
// (`SetPropSetter`: `this._x = v`, of one class and of two, and a setter that computes), and an own
// setter (`Object.defineProperty`). Not one of bench/run.ts's programs (it prints a table of its
// own): `tsun-dev run bench/micro/writes.js` (`TSUN_DERE=0` on the `dere` build), or `node
// bench/micro/writes.js [filter]` for V8's numbers (`--jitless` for its interpreter).
//
// Each case is a function of its own (its sites see what the case gives them) run `ROUNDS` times;
// a row is the best round in nanoseconds per write, and the same minus the base row.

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

// The base: the loop, the receiver read from an array of 8, and a test of it.
function base(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = xs[i & 7];
    if (x !== undefined) s++;
  }
  return s;
}
// One function per case, each with its own write site.
function ownOne(xs, n) {
  for (let i = 0; i < n; i++) xs[i & 7].v = i;
  return xs[0].v;
}
function ownTwo(xs, n) {
  for (let i = 0; i < n; i++) xs[i & 7].v = i;
  return xs[0].v;
}
function setter(xs, n) {
  for (let i = 0; i < n; i++) xs[i & 7].x = i;
  return xs[0]._x;
}
function setterTwo(xs, n) {
  for (let i = 0; i < n; i++) xs[i & 7].x = i;
  return xs[0]._x;
}
function setterObj(xs, n) {
  const o = { k: 1 };
  for (let i = 0; i < n; i++) xs[i & 7].x = o;
  return xs[0]._x.k;
}
function setterCalc(xs, n) {
  for (let i = 0; i < n; i++) xs[i & 7].c = i;
  return xs[0]._x;
}
function ownSetter(xs, n) {
  for (let i = 0; i < n; i++) xs[i & 7].x = i;
  return xs[0]._x;
}

// Objects of k shapes: { v, p<i % k> }.
function shapes(k) {
  const xs = [];
  for (let i = 0; i < 8; i++) {
    const o = { v: i };
    o["p" + (i % k)] = 1;
    xs.push(o);
  }
  return xs;
}
// Instances whose `x` is a setter of their class's prototype: `this._x = v`, and one that computes.
class P {
  constructor(i) {
    this._x = i;
  }
  set x(v) {
    this._x = v;
  }
  set c(v) {
    this._x = v * 2 + 1;
  }
}
// Subclasses: the setter's own write of `this._x` sees several shapes.
const subs = [class extends P {}, class extends P { constructor(i) { super(i); this.q = 1; } }];
// Plain objects with an own setter of one function (`Object.defineProperty`): one shape.
function withOwnSetter(i) {
  const o = { _x: i };
  Object.defineProperty(o, "x", { set: ownSet, configurable: true });
  return o;
}
function ownSet(v) {
  this._x = v;
}

const rows = [];
function row(name, f, arg) {
  if (filter && !name.includes(filter)) return;
  const [ns, sum] = best(f, arg, N);
  rows.push([name, ns, "base", sum]);
}

row("base", base, Array(8).fill(1));
row("own, one shape", ownOne, shapes(1));
row("own, 2 shapes (poly)", ownTwo, shapes(2));
row("setter: this._x = v", setter, Array.from({ length: 8 }, (_, i) => new P(i)));
row("setter: this._x = v, 2 classes", setterTwo, Array.from({ length: 8 }, (_, i) => new subs[i & 1](i)));
row("setter: this._x = v, an object", setterObj, Array.from({ length: 8 }, (_, i) => new P(i)));
row("setter: this._x = v * 2 + 1", setterCalc, Array.from({ length: 8 }, (_, i) => new P(i)));
row("own setter (defineProperty)", ownSetter, Array.from({ length: 8 }, (_, i) => withOwnSetter(i)));

const pad = (s, n) => (s + " ".repeat(n)).slice(0, n);
const num = (x) => (x < 100 ? x.toFixed(2) : x.toFixed(0)).padStart(7);
const byName = new Map(rows.map((r) => [r[0], r[1]]));
print_(pad("ns per write", 40) + "    all   - base");
let check = 0;
for (const [name, ns, b, sum] of rows) {
  const d = byName.has(b) && name !== b ? num(ns - byName.get(b)) : "";
  print_(pad(name, 40) + num(ns) + d);
  check += sum;
}
print_("checksum " + check);
