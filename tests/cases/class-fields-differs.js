// @skip(tree): by design: a bundler's tree gives an instance its class's fields at its `new` (docs/objects.md, "Class layouts"): a field over a `this` the parent closed is a redefinition there, and a property a constructor adds under a condition comes after the fields of the classes that extend it
// What a class's layout changes (docs/objects.md, "Class layouts"), as JS has it: a class field
// over a closed `this` or over a property the parent made non-configurable, and the order of an
// instance's properties when a constructor adds one under a condition before a derived class's
// fields are defined.
const t = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
class Frozen {
  constructor() {
    Object.freeze(this);
  }
}
class Field extends Frozen {
  f = 1;
}
print(t(() => new Field()));
class Defines {
  constructor() {
    Object.defineProperty(this, "f", { value: "parent's", writable: true });
  }
}
class Over extends Defines {
  f = 1;
}
print(t(() => new Over()));
class Configurable {
  constructor() {
    Object.defineProperty(this, "f", { value: "parent's", configurable: true });
  }
}
class Redefines extends Configurable {
  f = "child's";
}
const rd = new Redefines();
print(rd.f, JSON.stringify(Object.getOwnPropertyDescriptor(rd, "f")));


// The order of the properties: the parent's field, what its constructor added, the child's field.
class P {
  p = 1;
  constructor(flag) {
    if (flag) this.extra = 1;
  }
}
class Q extends P {
  q = this.p + 1;
}
print(JSON.stringify(new Q(true)), JSON.stringify(new Q(false)), Object.keys(new Q(true)).join());
// A field is not there before its initialiser ran.
class Early {
  constructor() {
    print("late" in this, Object.keys(this).join());
  }
}
class Late extends Early {
  late = 1;
}
print(Object.keys(new Late()).join());
