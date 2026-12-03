// Private members and inheritance: a derived class's fields and brand are defined when
// `super()` returns, in the order of the spec (methods first, then the fields in source order,
// public and private interleaved); a base class's private names are not the subclass's; a base
// constructor that returns another object gives the derived class's names to that object, once:
// a second time is a TypeError.
function attempt(label, f) {
  try {
    console.log(label, String(f()));
  } catch (e) {
    console.log(label, e.name, e.message);
  }
}

const log = [];
class Base {
  #base = log.push("base field");
  constructor() {
    log.push("base constructor");
  }
  static baseOf(o) {
    return o.#base;
  }
}
class Derived extends Base {
  a = log.push("a, method there: " + (#m in this));
  #b = log.push("b");
  c = log.push("c, b is " + this.#b);
  #m() {}
  constructor() {
    log.push("before super");
    super();
    log.push("after super, has b: " + (#b in this));
  }
}
const d = new Derived();
console.log(log.join(" | "));
attempt("base's field on a derived instance", () => Base.baseOf(d));

// A field of the same name in the base and the derived class: two names.
class P1 {
  #v = "p1";
  p1() {
    return this.#v;
  }
}
class P2 extends P1 {
  #v = "p2";
  p2() {
    return this.#v;
  }
}
const p = new P2();
console.log("same name", p.p1(), p.p2());

// Return override: the names go on the object the base returns.
class Returns {
  constructor(o) {
    return o;
  }
}
class Stamp extends Returns {
  #stamp = "stamped";
  #m() {
    return "method";
  }
  static read(o) {
    return o.#stamp + "," + o.#m();
  }
}
const target = { own: 1 };
new Stamp(target);
attempt("stamped object", () => Stamp.read(target));
console.log("keys", Object.keys(target).join(","), JSON.stringify(target));
attempt("stamped twice", () => new Stamp(target));
class MethodsOnly extends Returns {
  #m() {}
}
const t2 = {};
new MethodsOnly(t2);
attempt("brand twice", () => new MethodsOnly(t2));
const arr = [1, 2, 3];
new Stamp(arr);
attempt("array", () => Stamp.read(arr) + ":" + arr.length + ":" + JSON.stringify(arr));
const fn = function named() {};
new Stamp(fn);
attempt("function", () => Stamp.read(fn) + ":" + fn.name);
const typed = new Float32Array(2);
new Stamp(typed);
attempt("typed array", () => Stamp.read(typed) + ":" + typed.length);
const map = new Map([[1, 2]]);
new Stamp(map);
attempt("map", () => Stamp.read(map) + ":" + map.get(1));

// An implicit derived constructor with private methods only still defines the brand.
class Q1 {}
class Q2 extends Q1 {
  #m() {
    return "q2";
  }
  call() {
    return this.#m();
  }
}
console.log("implicit constructor", new Q2().call());
