// @env: TSUN_INLINE_OWN=1
// Small methods and getters put in their callers (docs/language.md, "Inlined calls";
// `TSUN_INLINE_OWN=1` names every call and read of a name one class declares): the results are
// the calls'. A method of one and two arguments, fewer arguments than parameters (undefined), a
// getter that reads a field and one that computes, a method that calls another small one (nested
// bodies), a static method, constants of every kind in a body (numbers past an 8-bit operand,
// strings, a BigInt, an array of constants, an object literal), a body with a loop and an early
// return, a parameter written in the body, `this` in a body inlined into a method.
class Vec {
  constructor(x, y) {
    this.x = x;
    this.y = y;
  }
  dot(o) {
    return this.x * o.x + this.y * o.y;
  }
  plus(o, k) {
    return new Vec(this.x + o.x * (k ?? 1), this.y + o.y * (k ?? 1));
  }
  get len2() {
    return this.dot(this);
  }
  get len() {
    return Math.sqrt(this.x * this.x + this.y * this.y);
  }
  get rawX() {
    return this.x;
  }
  scaled(k) {
    k = k * 2;
    return this.x * k;
  }
  describe(tag) {
    return tag + ":" + this.x + "," + this.y;
  }
  static zero() {
    return new Vec(0, 0);
  }
}

class Counter {
  constructor() {
    this.n = 0;
  }
  bump() {
    this.n++;
    return this;
  }
  firstOver(xs, limit) {
    for (let i = 0; i < xs.length; i++) {
      if (xs[i] > limit) return xs[i];
    }
    return -1;
  }
  sumTo(n) {
    let s = 0;
    for (let i = 0; i < n; i++) s += i;
    return s;
  }
  big() {
    return 12345678901234567890n + 1n;
  }
  table() {
    return [1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5, 8.5][this.n % 8];
  }
  pair() {
    return { a: this.n, b: "n=" + this.n };
  }
  far() {
    return this.n * 1234567.25 + 98765.5;
  }
  label() {
    return `count ${this.n}`;
  }
}

function run() {
  const a = new Vec(3, 4);
  const b = new Vec(1, 2);
  let s = 0;
  for (let i = 0; i < 5; i++) {
    s += a.dot(b) + a.len + b.len2 + a.rawX;
  }
  print(s);
  print(a.plus(b).describe("p"), a.plus(b, 3).describe("q"), a.plus(b, undefined).x);
  print(a.scaled(5), a.scaled(), Vec.zero().describe("z"));
  const c = new Counter();
  c.bump().bump().bump();
  print(c.n, c.firstOver([1, 5, 9, 12], 6), c.firstOver([1, 2], 6), c.sumTo(10));
  print(c.big(), c.table(), c.pair().a, c.pair().b, c.far(), c.label());
}
run();

// Inlined into a method and into the module's code.
class Box {
  constructor(v) {
    this.v = v;
  }
  get value() {
    return this.v;
  }
  twice() {
    return this.value * 2;
  }
  sumWith(others) {
    let t = this.twice();
    for (const o of others) t += o.value;
    return t;
  }
}
const boxes = [new Box(1), new Box(2), new Box(3)];
print(boxes[0].sumWith(boxes), new Box("s").twice(), new Box("ab").value);
