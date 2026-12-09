// Instance fields defined by the constructor's own code instead of a call of `%init` (class.rs,
// `inline_fields`), and by `DefField`'s cache: the order of initialisers against the constructor's
// parameters and body and against `super(...)`, `this` in an initialiser, computed keys, private
// fields and brands, a field over an accessor of the chain (defined, never set), the definitions
// JS refuses, and the classes that keep `%init` (a name the constructor declares, `new.target`,
// `super(...)` in an arrow). Each class is made many times, so the cached form runs too.
const log = [];
const note = (s, v) => (log.push(s), v);
// An instance's properties by name: where a constructor adds one under a condition before the
// fields of a derived class, their order is `class-fields-differs`'s case.
const byName = (o) => Object.keys(o).sort().map((k) => k + ":" + o[k]).join(",");

// A base class: the fields before the parameters' defaults, then the body.
class A {
  x = note("x", 1);
  y = note("y", this.x + 1);
  constructor(a = note("default", this.y)) {
    note("body " + a);
  }
}
for (let i = 0; i < 3; i++) new A();
print(log.join(","));
log.length = 0;

// Computed keys are converted once, where the class is made, in order with the methods'.
let k = 0;
class B {
  [note("k1", "a" + k++)] = 1;
  [note("m", "m")]() {}
  [note("k2", "b" + k++)] = this.a0 + 1;
  c = this.b1 * 10;
}
const b = [new B(), new B()];
print(log.join(","), JSON.stringify(b[1]), Object.keys(b[0]).join(","));
log.length = 0;

// A derived class: its fields right after `super(...)` returns, wherever the call is.
class P {
  p = note("p", 1);
  constructor(flag) {
    note("P body");
    if (flag) this.extra = 1;
  }
}
class Q extends P {
  q = note("q", this.p + 1);
  constructor(flag) {
    note("Q before");
    if (flag) super(true);
    else super(false);
    note("Q after " + this.q);
  }
}
for (let i = 0; i < 4; i++) new Q(i % 2 === 0);
print(log.join(","));
print(byName(new Q(true)), JSON.stringify(new Q(false)));
log.length = 0;

// An implicit derived constructor with fields.
class R extends P {
  r = this.p + 5;
}
print(JSON.stringify(new R(false)), byName(new R(true)));
log.length = 0;

// A field over an accessor up the chain, and over one of the class's own prototype: defined.
class G {
  set v(x) { note("setter " + x); }
  get v() { return "getter"; }
}
class H extends G {
  v = 7;
}
class I {
  w = 8;
  get w() { return "proto"; }
  set w(x) { note("own setter " + x); }
}
for (let i = 0; i < 3; i++) {
  const h = new H(), j = new I();
  print(h.v, Object.getOwnPropertyDescriptor(h, "v").writable, j.w, Object.keys(j).join(","));
}
print(log.length);

// What JS refuses: a field over a property the parent made not configurable, on an object the
// parent closed; a parent that returns another object gets the fields on that one.
class Fixed {
  constructor() {
    Object.defineProperty(this, "f", { value: 1, configurable: false });
  }
}
class F2 extends Fixed {
  f = 2;
}
class Closed {
  constructor() {
    return Object.preventExtensions({});
  }
}
class C2 extends Closed {
  g = 1;
}
const other = { mine: true };
class Ret {
  constructor() {
    return other;
  }
}
class R2 extends Ret {
  h = 3;
}
for (let i = 0; i < 2; i++) {
  try { new F2(); } catch (e) { print(e.constructor.name, e.message); }
  try { new C2(); } catch (e) { print(e.constructor.name, e.message); }
}
new R2();
print(JSON.stringify(other));

// Private fields and a brand, an arrow that keeps `this`.
class S {
  #n = 2;
  m = this.#n * 3;
  f = () => this.m + this.#twice();
  #twice() { return this.#n * 2; }
  static has(o) { return #n in o; }
}
for (let i = 0; i < 3; i++) {
  const s = new S();
  print(s.m, s.f(), S.has(s), Object.keys(s).join(","));
}

// The classes that keep `%init`: a name the constructor declares (the field sees the outer one),
// `new.target` (undefined in a field), `super(...)` in an arrow.
const shade = "outer";
class T {
  t = shade;
  nt = new.target;
  constructor(shade) {
    this.u = shade;
  }
}
const t = new T("param");
print(t.t, t.nt, t.u);
class U extends P {
  v = note("v", 9);
  constructor() {
    const go = () => super(false);
    go();
    note("U after " + this.v);
  }
}
new U();
print(log.join(","));
log.length = 0;

// An initialiser that throws: the error leaves the constructor.
class Thrower {
  a = 1;
  b = (() => { throw new Error("in b"); })();
}
try { new Thrower(); } catch (e) { print(e.message); }

// Reflect.construct with another new target: another prototype, another shape; and many shapes
// at one site (each instance's parent shape differs).
class V { a = 1; b = 2; }
class W {}
for (let i = 0; i < 3; i++) {
  const v = Reflect.construct(V, [], W);
  print(Object.getPrototypeOf(v) === W.prototype, v.a + v.b, JSON.stringify(new V()));
}
class Many {
  z = 1;
  constructor(n) {
    for (let i = 0; i < n; i++) this["k" + i] = i;
  }
}
class Late extends Many {
  late = 5;
}
let sum = 0;
for (let i = 0; i < 12; i++) {
  const m = new Late(i % 4);
  sum += m.late + m.z;
  if (i === 11) print(Object.keys(m).sort().join(","));
}
print(sum);
