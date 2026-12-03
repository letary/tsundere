// Reflect: each operation on objects of several kinds, what it answers where `Object`'s statics
// throw, the target checks and V8's messages.
const t = (f) => {
  try {
    const r = f();
    return Array.isArray(r) ? JSON.stringify(r.map(String)) : (typeof r === "object" && r !== null) || typeof r === "function" ? "obj" : String(r);
  } catch (e) {
    return e.name + ": " + e.message;
  }
};

print(typeof Reflect, String(Reflect), Object.keys(Reflect).length, Reflect.get.length, Reflect.apply.length, Reflect.construct.length);

// apply
print(Reflect.apply(Math.max, null, [1, 3, 2]), Reflect.apply(function (...args) {
  return this.v + args.join("");
}, { v: 10 }, { length: 2, 0: "a", 1: "b" }));
print(t(() => Reflect.apply(1, null, [])), t(() => Reflect.apply(undefined, null, [])), t(() => Reflect.apply(null)), t(() => Reflect.apply({}, null, [])), t(() => Reflect.apply("s", null, [])));
print(t(() => Reflect.apply(() => 1, null)), t(() => Reflect.apply(() => 1, null, 5)));

// construct
class Point {
  constructor(x, y) {
    this.x = x;
    this.y = y;
  }
}
const p = Reflect.construct(Point, [1, 2]);
print(p instanceof Point, p.x + p.y);
class Other {}
const q = Reflect.construct(Point, [3, 4], Other);
print(q instanceof Other, q instanceof Point, q.x, Object.getPrototypeOf(q) === Other.prototype);
function Plain(v) {
  this.v = v;
}
print(Reflect.construct(Plain, [7]).v, Reflect.construct(Array, [3, 4]).length, Reflect.construct(Map, []).size, Reflect.construct(Date, [0]).getTime());
const e = Reflect.construct(Error, ["msg"], TypeError);
print(e instanceof TypeError, e.message);
// (Of a function, V8's message quotes its source, which the engine does not keep.)
const name = (f) => t(f).split(":")[0];
print(name(() => Reflect.construct(() => 1, [])), name(() => Reflect.construct(Point, [], () => 1)), t(() => Reflect.construct(Point)), t(() => Reflect.construct(1, [])));

// defineProperty / getOwnPropertyDescriptor: false instead of a TypeError.
const o = {};
print(Reflect.defineProperty(o, "x", { value: 1 }), Reflect.defineProperty(o, "x", { value: 2 }), Reflect.defineProperty(o, "x", { value: 1 }), o.x);
print(Reflect.defineProperty(Object.preventExtensions({}), "y", { value: 1 }), Reflect.defineProperty(new Uint8Array(1), 5, { value: 1 }));
print(JSON.stringify(Reflect.getOwnPropertyDescriptor(o, "x")), Reflect.getOwnPropertyDescriptor(o, "nope"), JSON.stringify(Reflect.getOwnPropertyDescriptor([5], 0)));
print(t(() => Reflect.defineProperty(1, "x", {})), t(() => Reflect.defineProperty({}, "x", 1)), t(() => Reflect.getOwnPropertyDescriptor("s", 0)));

// deleteProperty: false for what is not configurable.
const d = { a: 1 };
Object.defineProperty(d, "fixed", { value: 2 });
print(Reflect.deleteProperty(d, "a"), "a" in d, Reflect.deleteProperty(d, "fixed"), d.fixed, Reflect.deleteProperty(d, "never"));
print(Reflect.deleteProperty(Object.freeze({ z: 1 }), "z"), Reflect.deleteProperty([1], "length"), t(() => Reflect.deleteProperty(1, "x")));

// get, with a receiver for getters.
const src = {
  plain: 1,
  get who() {
    return this.name;
  },
  name: "src",
};
print(Reflect.get(src, "plain"), Reflect.get(src, "who"), Reflect.get(src, "who", { name: "receiver" }), Reflect.get(Object.create(src), "who", { name: "heir" }));
print(Reflect.get([10, 20], 1), Reflect.get([10, 20], "length"), Reflect.get(new Float32Array([1.5]), 0), Reflect.get(src, "missing"), Reflect.get(src, Symbol.iterator));
const sym = Symbol("s");
print(Reflect.get({ [sym]: "symbol" }, sym), t(() => Reflect.get(1, "x")), t(() => Reflect.get(null, "x")));

// set: false where the property refuses the write.
const s = { a: 1 };
print(Reflect.set(s, "a", 2), s.a, Reflect.set(s, "b", 3), s.b);
print(Reflect.set(Object.freeze({ a: 1 }), "a", 2), Reflect.set(Object.defineProperty({}, "r", { value: 1 }), "r", 2));
const g = {
  get only() {
    return 1;
  },
};
let seen = 0;
const w = {
  set val(v) {
    seen = v;
  },
};
print(Reflect.set(g, "only", 2), Reflect.set(w, "val", 9), seen, Reflect.set(w, "val", 10, w), seen);
const arr = [1, 2];
print(Reflect.set(arr, 0, 5), Reflect.set(arr, "length", 1), arr.join(), t(() => Reflect.set(1, "x", 1)));

// has, ownKeys
const base = { inherited: 1 };
const h = Object.create(base);
h.own = 1;
print(Reflect.has(h, "own"), Reflect.has(h, "inherited"), Reflect.has(h, "toString"), Reflect.has(h, "nope"), Reflect.has([1], 0), Reflect.has([1], 1), Reflect.has([], "length"));
print(t(() => Reflect.has("s", "length")), t(() => Reflect.has(1, "x")));
const keys = { b: 1, 2: 1, a: 1, 1: 1, [sym]: 1 };
Object.defineProperty(keys, "hidden", { value: 1 });
print(t(() => Reflect.ownKeys(keys)), t(() => Reflect.ownKeys([1, 2])), t(() => Reflect.ownKeys(function f(a) {})), t(() => Reflect.ownKeys(1)));

// getPrototypeOf, setPrototypeOf: false instead of a TypeError.
const a = {};
const b = Object.create(a);
print(Reflect.getPrototypeOf(b) === a, Reflect.getPrototypeOf(Object.create(null)), Reflect.getPrototypeOf([]) === Array.prototype);
print(Reflect.setPrototypeOf(a, null), Reflect.getPrototypeOf(a), Reflect.setPrototypeOf(a, b), Reflect.setPrototypeOf(Object.preventExtensions({}), a), Reflect.setPrototypeOf(Object.prototype, a));
print(Reflect.setPrototypeOf(Object.preventExtensions({}), Object.prototype), t(() => Reflect.setPrototypeOf(a, 1)), t(() => Reflect.setPrototypeOf(1, null)), t(() => Reflect.getPrototypeOf(1)));

// isExtensible, preventExtensions
const x = {};
print(Reflect.isExtensible(x), Reflect.preventExtensions(x), Reflect.isExtensible(x), Reflect.preventExtensions(x), Object.isFrozen(x));
print(t(() => Reflect.isExtensible(1)), t(() => Reflect.preventExtensions("s")));

// A proxy: get, set, has, deleteProperty go through its traps; the rest to its target.
const log = [];
const target = { t: 1 };
const proxy = new Proxy(target, {
  get(tg, k, r) {
    log.push("get " + String(k) + (r === proxy ? " (proxy)" : r === target ? "" : " (other)"));
    return tg[k];
  },
  has(tg, k) {
    log.push("has " + String(k));
    return k in tg;
  },
});
print(Reflect.get(proxy, "t"), Reflect.get(proxy, "t", target), Reflect.has(proxy, "t"), log.join(", "));
print(Reflect.defineProperty(proxy, "added", { value: 2, enumerable: true }), target.added, Reflect.ownKeys(proxy).join(), Reflect.getPrototypeOf(proxy) === Object.prototype);
print(Reflect.isExtensible(proxy), Reflect.preventExtensions(proxy), Object.isExtensible(target), JSON.stringify(Reflect.getOwnPropertyDescriptor(proxy, "t")));
