// Object.defineProperty, defineProperties and getOwnPropertyDescriptor(s) on plain objects: the
// defaults of a new property, what a definition changes, data <-> accessor, the rules for a
// non-configurable property (ValidateAndApplyPropertyDescriptor), ToPropertyDescriptor's checks
// and order, and V8's messages.
const t = (f) => {
  try {
    const r = f();
    return typeof r === "object" && r !== null ? JSON.stringify(r) : String(r);
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
const desc = (o, k) => {
  const d = Object.getOwnPropertyDescriptor(o, k);
  if (d === undefined) return "undefined";
  return Object.keys(d)
    .map((f) => f + "=" + (typeof d[f] === "function" ? "fn" : String(d[f])))
    .join(",");
};

// A new property takes false for what the definition leaves out.
const o = {};
Object.defineProperty(o, "a", { value: 1 });
print(desc(o, "a"), o.a, Object.keys(o).length, JSON.stringify(o));
Object.defineProperty(o, "b", { value: 2, writable: true, enumerable: true, configurable: true });
print(desc(o, "b"), Object.keys(o).join());
Object.defineProperty(o, "c", {});
print(desc(o, "c"), "c" in o);
Object.defineProperty(o, "g", {
  get() {
    return this.b * 10;
  },
  enumerable: true,
});
print(desc(o, "g"), o.g, t(() => (o.g = 5)));
// Writes to what is not writable are TypeErrors in modules; an own non-writable one is read as is.
print(t(() => (o.a = 2)), o.a);
// A configurable property can become anything.
Object.defineProperty(o, "b", { value: 3, writable: false });
print(desc(o, "b"), t(() => (o.b = 4)));
Object.defineProperty(o, "b", { writable: true });
o.b = 5;
print(desc(o, "b"));
Object.defineProperty(o, "b", {
  get() {
    return "now an accessor";
  },
});
print(desc(o, "b"), o.b);
Object.defineProperty(o, "b", { value: "data again" });
print(desc(o, "b"), o.b);
Object.defineProperty(o, "b", { enumerable: false });
print(desc(o, "b"), Object.keys(o).join());
// An accessor's halves are changed one at a time.
let stored = 0;
Object.defineProperty(o, "h", {
  get() {
    return stored;
  },
  configurable: true,
});
Object.defineProperty(o, "h", {
  set(v) {
    stored = v * 2;
  },
});
o.h = 21;
print(desc(o, "h"), o.h);
Object.defineProperty(o, "h", { get: undefined });
print(desc(o, "h"), o.h);

// A non-configurable property: only what changes nothing, or makes a writable one read-only.
const n = {};
Object.defineProperty(n, "x", { value: 1, writable: true });
print(t(() => Object.defineProperty(n, "x", { value: 2 })), n.x);
print(t(() => Object.defineProperty(n, "x", { writable: false })), desc(n, "x"));
print(t(() => Object.defineProperty(n, "x", { writable: true })));
print(t(() => Object.defineProperty(n, "x", { value: 3 })), t(() => Object.defineProperty(n, "x", { value: 2 })));
print(t(() => Object.defineProperty(n, "x", { configurable: true })), t(() => Object.defineProperty(n, "x", { enumerable: true })));
print(t(() => Object.defineProperty(n, "x", { enumerable: false, configurable: false })), t(() => Object.defineProperty(n, "x", { get() {} })));
print(t(() => delete n.x), desc(n, "x"));
const nan = {};
Object.defineProperty(nan, "v", { value: NaN });
Object.defineProperty(nan, "z", { value: -0 });
print(t(() => Object.defineProperty(nan, "v", { value: NaN })), t(() => Object.defineProperty(nan, "z", { value: 0 })), t(() => Object.defineProperty(nan, "z", { value: -0 })));
const getter = () => 1;
const acc = {};
Object.defineProperty(acc, "p", { get: getter });
print(t(() => Object.defineProperty(acc, "p", { get: getter })), t(() => Object.defineProperty(acc, "p", { get: () => 1 })), t(() => Object.defineProperty(acc, "p", { value: 1 })));
print(t(() => Object.defineProperty(acc, "p", { set: undefined })), t(() => Object.defineProperty(acc, "p", { set() {} })));

// Symbols and index-like names are keys like any.
const s = Symbol("s");
const k = {};
Object.defineProperty(k, s, { value: "sym", enumerable: true });
Object.defineProperty(k, 1, { value: "one", enumerable: true });
Object.defineProperty(k, "0", { value: "zero" });
print(desc(k, s), desc(k, "1"), desc(k, 0), Object.keys(k).join(), Object.getOwnPropertySymbols(k).length);
print(t(() => (k[s] = 1)), JSON.stringify(Object.getOwnPropertyNames(k)));
// The key is converted once, before the descriptor is read.
const order = [];
Object.defineProperty(
  {},
  {
    toString() {
      order.push("key");
      return "q";
    },
  },
  {
    get value() {
      order.push("value");
      return 1;
    },
  },
);
print(order.join());

// ToPropertyDescriptor: its fields are read (inherited ones too) in the spec's order.
const read = [];
const fields = new Proxy(
  {},
  {
    has(target, f) {
      read.push("has " + f);
      return f === "value" || f === "enumerable";
    },
    get(target, f) {
      read.push("get " + f);
      return f === "value" ? 42 : 1;
    },
  },
);
const pr = {};
Object.defineProperty(pr, "f", fields);
print(read.join(), desc(pr, "f"));
const inherited = Object.create({ value: "from proto", enumerable: true });
Object.defineProperty(pr, "i", inherited);
print(desc(pr, "i"));
print(t(() => Object.defineProperty({}, "x", 1)), t(() => Object.defineProperty({}, "x", "s")));
print(t(() => Object.defineProperty({}, "x", { get: 1 })), t(() => Object.defineProperty({}, "x", { set: {} })));
print(t(() => Object.defineProperty({}, "x", { get() {}, value: 1 })), t(() => Object.defineProperty({}, "x", { set() {}, writable: false })));
print(t(() => Object.defineProperty({}, "x", { get: undefined, set: undefined })));
print(t(() => Object.defineProperty(1, "x", {})), t(() => Object.defineProperty(undefined, "x", {})), t(() => Object.defineProperty("s", "x", {})));
print(t(() => Object.defineProperty()), Object.defineProperty.length, Object.defineProperties.length);
// The object is returned.
const same = {};
print(Object.defineProperty(same, "x", { value: 1 }) === same, Object.defineProperties(same, {}) === same);

// defineProperties: every descriptor is read before any is applied; only enumerable own keys.
const many = Object.defineProperties(
  {},
  {
    a: { value: 1, enumerable: true },
    b: {
      get() {
        return 2;
      },
    },
    [s]: { value: 3 },
  },
);
print(desc(many, "a"), desc(many, "b"), desc(many, s), many.b);
const src = Object.create({ inheritedKey: { value: 1 } });
Object.defineProperty(src, "hidden", { value: { value: 1 }, enumerable: false });
src.shown = { value: 9, enumerable: true };
print(JSON.stringify(Object.getOwnPropertyNames(Object.defineProperties({}, src))));
const halfway = {};
print(t(() => Object.defineProperties(halfway, { a: { value: 1 }, b: 7 })), "a" in halfway);
const nc = Object.defineProperty({}, "x", { value: 1 });
print(t(() => Object.defineProperties(nc, { y: { value: 2 }, x: { value: 3 } })), "y" in nc);
print(t(() => Object.defineProperties({}, null)), t(() => Object.defineProperties(1, {})), t(() => Object.defineProperties({}, "ab")), t(() => Object.defineProperties({}, "")));

// getOwnPropertyDescriptor(s): own properties only; ToObject first.
const base = { inheritedOnly: 1 };
const child = Object.create(base, { own: { value: "o", enumerable: true } });
print(desc(child, "own"), desc(child, "inheritedOnly"), desc(child, "toString"));
print(t(() => Object.getOwnPropertyDescriptor(null, "x")), t(() => Object.getOwnPropertyDescriptor(undefined)), desc(1, "x"), desc(true, "valueOf"));
const all = Object.getOwnPropertyDescriptors(o);
print(Object.keys(all).join(), all.g.enumerable, typeof all.g.get, all.g.set, all.a.writable);
print(JSON.stringify(Object.getOwnPropertyDescriptors({ x: 1, [s]: 2 })), Object.getOwnPropertySymbols(Object.getOwnPropertyDescriptors({ [s]: 2 })).length);
print(JSON.stringify(Object.getOwnPropertyDescriptors(5)), t(() => Object.getOwnPropertyDescriptors(null)));
