// `super` in an object literal's methods, getters and setters: the literal is their home
// object, so `super.x` reads from its prototype (whatever it is when the method runs), with
// `this` as the receiver.
const base = {
  name: "base",
  hi() {
    return "base hi " + this.name;
  },
  get g() {
    return "g of " + this.name;
  },
};
const o = {
  __proto__: base,
  name: "o",
  hi() {
    return "o > " + super.hi();
  },
  get g() {
    return super.g + "!";
  },
  arrow() {
    return (() => super.hi())();
  },
  [Symbol.iterator]() {
    return super.name;
  },
  *gen() {
    yield super.name;
  },
  async am() {
    return super.name;
  },
  computed(k) {
    return super[k];
  },
};
print(o.hi(), o.g, o.arrow(), o[Symbol.iterator](), [...o.gen()].join(), o.computed("name"));
o.am().then((v) => print("async", v));

// The home object is fixed: a method moved elsewhere still reads the literal's prototype.
const moved = { name: "moved", hi: o.hi };
print(moved.hi());

// The prototype is read when `super` is evaluated.
const other = {
  hi() {
    return "other hi";
  },
};
Object.setPrototypeOf(o, other);
print(o.hi());

// Nested literals: each method's `super` is its own literal's; an arrow sees its enclosing
// method's.
const outer = {
  __proto__: { who: "outer proto" },
  m() {
    const inner = {
      __proto__: { who: "inner proto" },
      n() {
        return super.who;
      },
      fromArrow: () => super.who,
    };
    return [super.who, inner.n(), inner.fromArrow()].join(" / ");
  },
};
print(outer.m());

// (The key of `super[k]` converts after the base is read, as the spec has it; V8 converts it
// first, so a key that changes the prototype is left out.)

// No prototype: reading through `super` is a TypeError; `delete super.x` a ReferenceError.
const lone = {
  m() {
    return super.x;
  },
  d() {
    delete super.x;
  },
};
Object.setPrototypeOf(lone, null);
for (const f of ["m", "d"]) {
  try {
    lone[f]();
  } catch (e) {
    print(e.constructor.name, e.message);
  }
}

// Writes through `super`: the receiver gets the property, a setter on the chain runs with it.
const sb = {
  set y(v) {
    print("setter", v, this === so);
  },
  z: 1,
};
const so = {
  __proto__: sb,
  m() {
    super.y = 5;
    super.w = 6;
    super.z += 10;
    super["q" + 1] = 3;
    return super.z;
  },
};
print(so.m(), Object.keys(so).join(","), so.w, so.z, sb.z);
