// Classes: declarations and expressions, the constructor, methods, getters and setters, static
// methods and fields, instance fields with initialisers, computed method names.
class Vec {
  x = 0;
  y = 0;
  static count = 0;
  constructor(x, y) {
    this.x = x;
    this.y = y;
    Vec.count++;
  }
  add(o) {
    return new Vec(this.x + o.x, this.y + o.y);
  }
  get len2() {
    return this.x * this.x + this.y * this.y;
  }
  set both(v) {
    this.x = v;
    this.y = v;
  }
  static zero() {
    return new Vec(0, 0);
  }
  toString() {
    return `(${this.x}, ${this.y})`;
  }
}
const a = new Vec(1, 2);
const b = a.add(new Vec(3, 4));
print(b.x, b.y, b.len2, `${b}`, "" + Vec.zero(), Vec.count);
b.both = 7;
print(b.x, b.y, b.len2, typeof Vec, Vec.name, Vec.length, b instanceof Vec, b.constructor === Vec);

// fields are initialised in order, each seeing the ones before; `this` is the instance
let order = [];
function note(what, v) {
  order.push(what);
  return v;
}
class Fields {
  a = note("a", 1);
  b = note("b", this.a + 1);
  c;
  constructor() {
    order.push("ctor " + this.b);
  }
}
const fl = new Fields();
print(order.join(" "), fl.a, fl.b, fl.c, "c" in fl);

// a class without a constructor; an anonymous class takes its binding's name
const Anon = class {
  hello() {
    return "hi";
  }
};
const Named = class Inner {
  who() {
    return Inner.name;
  }
};
print(new Anon().hello(), Anon.name, Named.name, new Named().who());

// methods are on the prototype, shared, and not enumerable: spread copies the fields only
const v1 = new Vec(5, 6);
const v2 = new Vec(7, 8);
const copy = { ...v1 };
print(v1.add === v2.add, copy.x, copy.y, copy.add, "add" in v1);

// computed method names, and a getter / setter pair under one name
const key = "dyn";
let n = 0;
class Computed {
  [key + "Method"]() {
    return "dynamic";
  }
  ["lit" + 1]() {
    return "literal";
  }
  get [key]() {
    return n;
  }
  set [key](v) {
    n = v * 2;
  }
  static [key + "Static"]() {
    return "static dynamic";
  }
}
const cm = new Computed();
cm.dyn = 21;
print(cm.dynMethod(), cm.lit1(), cm.dyn, Computed.dynStatic(), cm.dynMethod.name);

// static members: `this` in a static method is the class; static fields see earlier ones
class Config {
  static base = 10;
  static doubled = Config.base * 2;
  static self = this;
  static get triple() {
    return this.base * 3;
  }
  static make() {
    return this === Config;
  }
}
print(Config.base, Config.doubled, Config.self === Config, Config.triple, Config.make());

// static blocks run once, in order with the static fields
class Blocks {
  static log = [];
  static {
    this.log.push("block 1");
  }
  static mid = this.log.push("field");
  static {
    this.log.push("block 2");
  }
}
print(Blocks.log.join(", "), Blocks.mid);

// a class declaration is in its dead zone until it runs; its own name inside is constant
try {
  new Early();
} catch (e) {
  print(e.name);
}
class Early {}
class Self {
  static me() {
    return Self;
  }
}
const SelfRef = Self;
print(SelfRef.me() === Self);

// calling a class without `new`
try {
  Vec(1, 2);
} catch (e) {
  print(e.name, e.message);
}

// getters and setters inherited by every instance, overridden by an own field
class Temp {
  c = 0;
  get f() {
    return this.c * 9 / 5 + 32;
  }
  set f(v) {
    this.c = (v - 32) * 5 / 9;
  }
}
const t = new Temp();
t.f = 212;
print(t.c, t.f);

// a class's `prototype` cannot be replaced (strict mode); a method can
try {
  Temp.prototype = {};
} catch (e) {
  print(e.name, typeof Temp.prototype.constructor);
}
Temp.prototype.extra = function () {
  return "added";
};
print(t.extra());
