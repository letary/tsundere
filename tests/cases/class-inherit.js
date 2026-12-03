// Inheritance: `extends`, `super(...)`, `super.method(...)`, three levels, overrides, inherited
// and overridden accessors, static inheritance, the order fields and constructors run in.
const log = [];
function note(what, v) {
  log.push(what);
  return v;
}
class Shape {
  kind = note("Shape field", "shape");
  constructor(name) {
    log.push("Shape ctor " + name);
    this.name = name;
  }
  area() {
    return 0;
  }
  describe() {
    return `${this.name}: ${this.kind} of area ${this.area()}`;
  }
  get label() {
    return "<" + this.name + ">";
  }
  static create(name) {
    return new this(name);
  }
  static family() {
    return "shapes";
  }
}
class Rect extends Shape {
  kind = note("Rect field", "rect");
  constructor(w, h) {
    log.push("Rect ctor before super");
    super("rect " + w + "x" + h);
    log.push("Rect ctor after super");
    this.w = w;
    this.h = h;
  }
  area() {
    return this.w * this.h;
  }
  get label() {
    return "[" + super.label + "]";
  }
}
class Square extends Rect {
  constructor(s) {
    super(s, s);
    this.kind = "square";
  }
  describe() {
    return "Square! " + super.describe();
  }
  static family() {
    return "squares, " + super.family();
  }
}
const sq = new Square(3);
print(log.join(" | "));
print(sq.describe(), sq.label, sq.area());
print(sq instanceof Square, sq instanceof Rect, sq instanceof Shape, new Rect(1, 2) instanceof Square);
print(Square.family(), Rect.family(), Square.create === Shape.create);
// a static method inherited runs with the derived class as `this`
const made = Rect.create(2);
print(made instanceof Rect, made.name, made.w);

// implicit constructors forward their arguments; a derived class with fields too
class Base {
  constructor(a, b, c) {
    this.args = [a, b, c].join(",");
  }
}
class NoFields extends Base {}
class WithFields extends Base {
  tag = "t:" + this.args;
}
class Deeper extends WithFields {}
print(new NoFields(1, 2, 3).args, new WithFields(4, 5).tag, new Deeper(6).tag, new Deeper(7) instanceof WithFields);

// the derived constructor returns an object of its own
class Replacer extends Base {
  constructor() {
    super(0);
    return { replaced: true };
  }
}
const r = new Replacer();
print(r.replaced, r instanceof Replacer);

// super.method with `this` of the caller, through a three-level chain of overrides
class L1 {
  m() {
    return "L1(" + this.id + ")";
  }
}
class L2 extends L1 {
  m() {
    return "L2>" + super.m();
  }
}
class L3 extends L2 {
  id = 3;
  m() {
    return "L3>" + super.m();
  }
}
print(new L3().m());

// an accessor overridden by a data field of the subclass
class HasGetter {
  get v() {
    return "getter";
  }
}
class HasField extends HasGetter {
  v = "field";
}
print(new HasGetter().v, new HasField().v);

// a setter on the parent's prototype runs for a plain assignment in the child
class Watched {
  set value(v) {
    this.seen = "set " + v;
  }
}
class Child extends Watched {
  constructor() {
    super();
    this.value = 42;
  }
}
const ch = new Child();
print(ch.seen, ch.value);

// arrows in a derived constructor see its `this` once super() has run
class Arrowed extends Base {
  constructor() {
    super("x");
    const get = () => this.args;
    this.got = get();
  }
}
print(new Arrowed().got);

// a class expression as the heritage, and `extends null`
const Mixed = class extends (class { hi() { return "mixin"; } }) {};
print(new Mixed().hi());
class FromNull extends null {}
try {
  new FromNull();
} catch (e) {
  print(e.name);
}
