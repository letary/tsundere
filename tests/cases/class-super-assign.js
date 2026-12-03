// Writes to `super` properties (PutValue of a super reference): [[Set]] on the home object's
// prototype with `this` as the receiver. A data property found up the chain (or none) becomes
// the receiver's own; a setter runs with the receiver; a read-only one is a TypeError.
class A {
  constructor() {
    this.v = 1;
  }
  set s(x) {
    print("A's setter", x, this.constructor.name);
  }
}
A.prototype.shared = "proto";
class B extends A {
  m() {
    super.v = 2;
    super.shared = "own";
    super.s = 3;
    return [this.v, this.shared, A.prototype.shared, Object.keys(this).join()].join(" ");
  }
  compound() {
    this.n = 10;
    super.n += 5;
    super.n++;
    ++super.n;
    super.missing ??= "set";
    super.n ||= 0;
    return [this.n, this.missing].join(" ");
  }
  static s() {
    super.k = 1;
    return [this.k, Object.hasOwn(this, "k"), Object.hasOwn(A, "k")].join(" ");
  }
}
const b = new B();
print(b.m());
print(b.compound());
print(B.s());

// A computed key: evaluated once. (It converts once for a compound write, as the spec has it;
// V8 converts it for the read and again for the write, so the count is left out.)
const key = {
  toString() {
    return "c";
  },
};
class C extends A {
  m() {
    this.c = 1;
    super[key] += 1;
    super[key] = super[key] * 10;
    return this.c;
  }
}
print(new C().m());

// Read-only and getter-only properties refuse; the right side runs first.
const frozen = Object.freeze({ q: 1 });
const o = {
  __proto__: frozen,
  m() {
    super.q = 2;
  },
};
try {
  o.m();
} catch (e) {
  print(e.constructor.name);
}
class D {
  get only() {
    return 1;
  }
}
class E extends D {
  m() {
    super.only = 2;
  }
}
try {
  new E().m();
} catch (e) {
  print(e.constructor.name);
}

// The base is the prototype when the reference is made, before the right side runs.
let count = 0;
class F {
  static m() {
    super.x = count += 1;
  }
}
Object.setPrototypeOf(F, null);
try {
  F.m();
} catch (e) {
  print(e.constructor.name, e.message, count);
}

// Destructuring and loops write through `super` too.
const target = {
  __proto__: {},
  m() {
    [super.a, super.b] = [1, 2];
    ({ c: super.c } = { c: 3 });
    for (super.d of [4]);
    return [this.a, this.b, this.c, this.d].join();
  },
};
print(target.m());

// `this` must be bound before a write in a derived constructor.
class G extends A {
  constructor() {
    try {
      super.x = 1;
    } catch (e) {
      print(e.constructor.name);
    }
    super();
  }
}
new G();
