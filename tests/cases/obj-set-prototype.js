// Object.create and Object.setPrototypeOf: objects of any prototype (one of the program's, the
// realm's, null), a prototype changed on plain objects, class instances, functions (the pattern
// compiled classes use for statics), arrays, typed arrays and objects past the dictionary limit;
// cycles, a non-extensible object, Object.prototype, the checks and V8's messages. The objects
// made here hold counts on their prototypes, so the counts must still balance at exit.
const t = (f) => {
  try {
    const r = f();
    return (typeof r === "object" && r !== null) || typeof r === "function" ? "obj" : String(r);
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
const P = Object.getPrototypeOf;

// Object.create
const base = {
  greet() {
    return "hi " + this.name;
  },
};
const c1 = Object.create(base);
c1.name = "c1";
print(c1.greet(), P(c1) === base, Object.keys(c1).join(), base.isPrototypeOf(c1), "greet" in c1);
const bare = Object.create(null);
bare.x = 1;
print(P(bare), typeof bare.toString, Object.keys(bare).join(), "x" in bare, JSON.stringify(bare));
print(P(Object.create(Object.prototype)) === Object.prototype, P(Object.create(Array.prototype)) === Array.prototype, Array.isArray(Object.create(Array.prototype)));
print(t(() => Object.create(1)), t(() => Object.create()), t(() => Object.create("p")), t(() => Object.create(undefined)), Object.create.length);
const withProps = Object.create(base, { name: { value: "props", enumerable: true }, hidden: { value: 2 } });
print(withProps.greet(), withProps.hidden, Object.keys(withProps).join());
// Many objects of one prototype share their layouts; the prototype lives while they do.
let sum = 0;
function makeMany(proto) {
  const list = [];
  for (let i = 0; i < 50; i++) {
    const o = Object.create(proto);
    o.i = i;
    list.push(o);
  }
  return list;
}
for (const o of makeMany({ base: 100 })) sum += o.i + o.base;
print(sum);

// setPrototypeOf on plain objects: what is found changes, own properties stay.
const a = { own: "a" };
const pa = { from: "pa" };
const pb = { from: "pb", extra: true };
Object.setPrototypeOf(a, pa);
print(a.from, a.own, P(a) === pa);
Object.setPrototypeOf(a, pb);
print(a.from, a.extra, a.own, Object.keys(a).join());
Object.setPrototypeOf(a, null);
print(a.from, P(a), typeof a.hasOwnProperty, a.own);
Object.setPrototypeOf(a, Object.prototype);
print(a.hasOwnProperty("own"), String(a));
print(Object.setPrototypeOf(a, pa) === a, Object.setPrototypeOf(1, null), Object.setPrototypeOf("s", {}), Object.setPrototypeOf.length);
print(t(() => Object.setPrototypeOf(undefined, {})), t(() => Object.setPrototypeOf(null, null)), t(() => Object.setPrototypeOf({}, 1)), t(() => Object.setPrototypeOf({})));
// Cycles, a non-extensible object, Object.prototype.
const x = {};
const y = Object.create(x);
const z = Object.create(y);
print(t(() => Object.setPrototypeOf(x, z)), t(() => Object.setPrototypeOf(x, x)), t(() => Object.setPrototypeOf(x, y)));
const closed = Object.preventExtensions({});
print(t(() => Object.setPrototypeOf(closed, x)), t(() => Object.setPrototypeOf(closed, Object.prototype)), P(closed) === Object.prototype);
print(t(() => Object.setPrototypeOf(Object.prototype, {})), t(() => Object.setPrototypeOf(Object.prototype, null)));

// A class instance moved to another class, and a prototype changed under its instances.
class Cat {
  sound() {
    return "meow";
  }
}
class Dog {
  sound() {
    return "woof";
  }
}
const pet = new Cat();
Object.setPrototypeOf(pet, Dog.prototype);
print(pet.sound(), pet instanceof Dog, pet instanceof Cat, pet.constructor === Dog);
const animal = {
  kind() {
    return "animal";
  },
};
Object.setPrototypeOf(Cat.prototype, animal);
const tom = new Cat();
print(tom.kind(), tom.sound(), tom instanceof Cat, Object.prototype.isPrototypeOf(tom));
// Functions: statics inherited the way compiled classes set them up.
function Base(v) {
  this.v = v;
}
Base.create = function (v) {
  return new this(v);
};
Base.prototype.get = function () {
  return this.v;
};
function Derived(v) {
  Base.call(this, v * 2);
}
Object.setPrototypeOf(Derived, Base);
Object.setPrototypeOf(Derived.prototype, Base.prototype);
const d = Derived.create(5);
print(d.get(), d instanceof Derived, d instanceof Base, P(Derived) === Base, typeof Derived.call, Derived.name, Derived.length);
// A class constructor given another parent: its statics are found there, `new` still makes its
// own instances (the shape `new` remembers is the constructor's old one).
class Left {
  static where() {
    return "left";
  }
}
class Right {
  static where() {
    return "right";
  }
}
class Moved extends Left {
  constructor() {
    super();
    this.made = true;
  }
}
for (let i = 0; i < 3; i++) new Moved();
Object.setPrototypeOf(Moved, Right);
const mv = new Moved();
print(Moved.where(), mv.made, mv instanceof Moved, mv instanceof Left, P(Moved) === Right, Object.keys(mv).join());
const plainFn = () => 1;
Object.setPrototypeOf(plainFn, null);
print(typeof plainFn, plainFn(), typeof plainFn.call, P(plainFn));
// An array and a typed array keep their elements.
const arr = [1, 2, 3];
Object.setPrototypeOf(arr, {
  total() {
    return this[0] + this[1] + this[2];
  },
});
print(arr.total(), arr.length, Array.isArray(arr), typeof arr.map);
Object.setPrototypeOf(arr, Array.prototype);
print(arr.map((v) => v * 2).join());
const ta = new Float64Array([1.5, 2.5]);
Object.setPrototypeOf(ta, {
  first() {
    return this[0];
  },
});
print(ta.first(), ta[1]);
// An object past the dictionary limit.
const dict = {};
for (let i = 0; i < 70; i++) dict["k" + i] = i;
Object.setPrototypeOf(dict, base);
dict.name = "dict";
print(dict.greet(), dict.k69, Object.keys(dict).length);
Object.setPrototypeOf(dict, null);
print(typeof dict.greet, dict.k0);
// A prototype that is itself past the dictionary limit.
const bigProto = {};
for (let i = 0; i < 70; i++) bigProto["m" + i] = i;
const heir = Object.create(bigProto);
print(heir.m42, Object.keys(heir).length);
Object.setPrototypeOf(bigProto, { deep: "deep" });
print(heir.deep, heir.m1);

// getPrototypeOf / isPrototypeOf after all of it.
print(P(pet) === Dog.prototype, P(Cat.prototype) === animal, P(animal) === Object.prototype, Dog.prototype.isPrototypeOf(pet));
