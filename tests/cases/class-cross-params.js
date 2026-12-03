// Classes meet the parameter and argument forms: rest, default and destructured parameters of
// constructors and methods, spread arguments to `new`, `super(...)` and `super.m(...)`, and the
// implicit constructor of a derived class with fields called with a spread.
class Base {
  constructor(a, b = a * 2, ...rest) {
    this.a = a;
    this.b = b;
    this.rest = rest;
  }
  sum({ x, y = 10 } = {}, [p, q] = [1, 2], ...more) {
    return x + y + p + q + more.length + this.a;
  }
}

class Derived extends Base {
  tag = "d";
  constructor(...args) {
    super(...args);
    this.n = args.length;
  }
  sum(...xs) {
    return super.sum(...xs) * 2;
  }
}

const d = new Derived(1, undefined, 3, 4);
print(d.a, d.b, d.rest.join(), d.n, d.tag);
print(d.sum({ x: 1 }, [2, 3], 9, 9), d.sum({ x: 0 }));
const args = [5, 6];
const e = new Derived(...args, ...[7], 8);
print(e.a, e.b, e.rest.join(), e.n);

// The implicit constructor forwards whatever it gets: a spread, none, more than the parent takes.
class Implicit extends Base {
  f = this.a + this.b;
}
const i = new Implicit(...[2, 3, 4]);
print(i.a, i.b, i.rest.join(), i.f);
function make(...xs) {
  return new Implicit(...xs);
}
print(make(1).f, make().a, make(1, 2, 3, 4, 5).rest.length);

// A bound class is constructed with its bound arguments first.
const Bound = Implicit.bind(null, 8);
const bi = new Bound(9);
print(bi.a, bi.b, bi.f, bi instanceof Implicit);

// Defaults see earlier parameters and `this` of the method; a default that calls `new` runs
// before the body, inside the constructor that is being run.
class Counter {
  static made = 0;
  constructor(start = 0, step = start + 1) {
    Counter.made++;
    this.value = start;
    this.step = step;
  }
  next(by = this.step, { scale = 1 } = {}) {
    this.value += by * scale;
    return this;
  }
}
class Pair {
  constructor(left = new Counter(1), right = new Counter(left.value + 1)) {
    this.left = left;
    this.right = right;
  }
}
const pr = new Pair();
print(pr.left.value, pr.right.value, Counter.made);
print(new Counter(3).next().next(undefined, { scale: 2 }).value);

// Methods with patterns that capture `this` in a default.
class Reader {
  constructor(v) {
    this.v = v;
  }
  read({ get = () => this.v, map = (x) => x * 2 } = {}) {
    return map(get());
  }
}
const r = new Reader(21);
print(r.read(), r.read({ map: (x) => -x }), r.read({ get: () => 1 }));
