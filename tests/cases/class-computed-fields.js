// Fields under computed keys: each key converted once, where the class is evaluated, in order
// with the computed method keys; the field defined under it by every instance (or once, static);
// an anonymous function as the value named after the key.
const log = [];
const key = (k) => {
  log.push("key " + String(k));
  return k;
};
const sym = Symbol("s");
class A {
  [key("a")] = log.push("init a");
  [key("m")]() {
    return "m";
  }
  static [key("s")] = log.push("init s");
  [key("b")];
  static [key(sym)] = "by symbol";
  [key(1)] = function () {};
  ["x" + 1] = () => 0;
  static [key("c")] = class {};
  [key("d")] = "plain";
}
print(log.join(", "));
const a = new A();
print(log.join(", "));
print(Object.keys(a).join(","), a.b, a[1].name, a.x1.name, A.c.name, A[sym], a.m());

// Evaluated once per class evaluation, not per instance.
let n = 0;
class B {
  [n++] = n;
  [n++] = n;
}
print(JSON.stringify(new B()), JSON.stringify(new B()), n);

// A key object converts once (ToPropertyKey), its symbol result kept.
const converts = [];
const obj = {
  toString() {
    converts.push("toString");
    return "fromObj";
  },
};
const toSym = {
  [Symbol.toPrimitive]() {
    converts.push("toPrimitive");
    return sym;
  },
};
class C {
  [obj] = 1;
  [toSym] = 2;
}
new C();
new C();
print(converts.join(","), Object.keys(new C()).join(","), new C()[sym]);

// A class per evaluation: each has the keys of its own evaluation.
const make = (k) =>
  class {
    [k] = k;
    static [k + "S"] = true;
  };
const K1 = make("one"), K2 = make("two");
print(Object.keys(new K1()).join(), Object.keys(new K2()).join(), K1.oneS, K2.twoS, K1.twoS);

// An error in a key stops the class; a static `prototype` cannot be defined.
try {
  class D {
    [(() => { throw new Error("in the key"); })()] = 1;
  }
} catch (e) {
  print(e.message);
}
try {
  class E {
    static ["prototype"] = 1;
  }
} catch (e) {
  print(e.constructor.name);
}
const pk = "prototype";
class F {
  [pk] = "instance field named prototype";
  ["constructor"] = "own constructor";
}
print(new F().prototype, new F().constructor);

// The class's own name is in its dead zone while the keys are evaluated.
try {
  class G {
    [G] = 1;
  }
} catch (e) {
  print(e.constructor.name);
}

// Private names are visible in the keys of the class that declares them.
class H {
  static #p = "pv";
  static [H2key()] = 1;
}
function H2key() {
  return "h";
}
print(Object.keys(H).join());

// Derived classes: the keys of each class, the fields after super().
class Base {
  [key("base")] = "b";
}
class Derived extends Base {
  [key("derived")] = this.base + "d";
}
print(JSON.stringify(new Derived()));
