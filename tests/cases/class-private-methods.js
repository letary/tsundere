// Private methods and accessors: called with the receiver as `this`, one function per class
// evaluation (the same for every instance), named `#m` / `get #a`; not writable; a getter
// without a setter and the reverse are TypeErrors, after the receiver's check; a receiver the
// class did not make is a TypeError naming the class; generator and async methods; `super` in a
// private method; methods exist before the field initialisers run.
function attempt(label, f) {
  try {
    console.log(label, String(f()));
  } catch (e) {
    console.log(label, e.name, e.message);
  }
}

class Shape {
  #w;
  #h;
  early = this.#area();
  constructor(w, h) {
    this.#w = w;
    this.#h = h;
  }
  #area() {
    return this.#w * this.#h;
  }
  get #size() {
    return this.#area();
  }
  set #size(v) {
    this.#w = v;
    this.#h = 1;
  }
  get #ro() {
    return "ro";
  }
  set #wo(v) {
    this.last = v;
  }
  describe() {
    return [this.#area(), this.#size, this.early].join(",");
  }
  resize(v) {
    this.#size = v;
    this.#size += 1;
    return this.#size;
  }
  static m(o) {
    return o.#area;
  }
  static writeMethod(o) {
    o.#area = 1;
  }
  static readRo(o) {
    return o.#ro;
  }
  static writeRo(o) {
    o.#ro = 1;
  }
  static readWo(o) {
    return o.#wo;
  }
  static writeWo(o, v) {
    o.#wo = v;
    return o.last;
  }
  static call(o) {
    return o.#area();
  }
}

const s = new Shape(2, 3);
console.log("describe", s.describe());
console.log("resize", s.resize(5));
const f1 = Shape.m(s);
const f2 = Shape.m(new Shape(1, 1));
console.log("one function", f1 === f2, typeof f1, f1.name, f1.length);
console.log("called loose", Shape.m(s).call(new Shape(4, 4)));
attempt("write method", () => Shape.writeMethod(s));
attempt("write method on plain", () => Shape.writeMethod({}));
attempt("getter only, read", () => Shape.readRo(s));
attempt("getter only, write", () => Shape.writeRo(s));
attempt("setter only, read", () => Shape.readWo(s));
attempt("setter only, write", () => Shape.writeWo(s, 9));
attempt("setter only, write on plain", () => Shape.writeWo({}, 9));
attempt("call on plain", () => Shape.call({}));
attempt("call on prototype", () => Shape.call(Shape.prototype));
attempt("read method on undefined", () => {
  try {
    Shape.m(undefined);
  } catch (e) {
    return e.name;
  }
});
const Anonymous = class {
  #m() {}
  static call(o) {
    o.#m();
  }
};
attempt("anonymous class", () => Anonymous.call({}));
const Named = class Inner {
  #m() {}
  static call(o) {
    o.#m();
  }
};
attempt("named class expression", () => Named.call({}));

// The accessor's halves, named.
class Names {
  get #a() {
    return 1;
  }
  set #a(v) {}
  static names(o) {
    return typeof o.#a;
  }
}
console.log("accessor", Names.names(new Names()));

// Generator and async private methods, `super` inside one, arguments and `this`.
class Parent {
  greet() {
    return "parent";
  }
}
class Child extends Parent {
  *#gen(n) {
    for (let i = 0; i < n; i++) yield i * 10;
  }
  async #later(v) {
    return v + 1;
  }
  #sup() {
    return super.greet() + "+child";
  }
  #args(...rest) {
    return rest.length + ":" + (this instanceof Child);
  }
  run() {
    return [[...this.#gen(3)].join("/"), this.#sup(), this.#args(1, 2, 3)].join(",");
  }
  later() {
    return this.#later(41);
  }
}
const ch = new Child();
console.log("child", ch.run());
ch.later().then((v) => console.log("async", v));

// A private method's receiver check runs on every instance, however it was made.
class Pt {
  #x;
  constructor(x) {
    this.#x = x;
  }
  #dist(o) {
    return Math.abs(this.#x - o.#x);
  }
  dist(o) {
    return this.#dist(o);
  }
}
let total = 0;
for (let i = 0; i < 200; i++) {
  total += new Pt(i).dist(new Pt(2 * i));
}
console.log("loop", total);
attempt("argument without the field", () => new Pt(1).dist({}));
