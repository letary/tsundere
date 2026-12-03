// Proxy: the get / set / has / deleteProperty / apply traps, the target behind a missing trap,
// keys of every kind, the listing of keys and the prototype (the target's).
const log = [];
const target = { a: 1, b: 2 };
const p = new Proxy(target, {
  get(t, k, receiver) {
    log.push("get " + String(k) + (receiver === p ? " self" : ""));
    return k in t ? t[k] : "missing:" + String(k);
  },
  set(t, k, v, receiver) {
    log.push("set " + String(k) + "=" + v);
    t[k] = v * 2;
    return true;
  },
  has(t, k) {
    log.push("has " + String(k));
    return k === "ghost" || k in t;
  },
  deleteProperty(t, k) {
    log.push("delete " + String(k));
    return delete t[k];
  },
});
print(p.a, p.zzz, p["b"], p[0], p[Symbol.iterator] === undefined);
p.c = 5;
p["d"] = 6;
p[1] = 7;
print(target.c, target.d, target[1], "a" in p, "ghost" in p, "nope" in p, 1 in p);
print(delete p.a, delete p["d"], Object.keys(target).join(","));
print(log.join("; "));

// No traps: everything goes to the target.
const plain = new Proxy({ x: 1, get twice() { return this.x * 2; } }, {});
plain.y = 2;
print(plain.x, plain.y, plain.twice, "y" in plain, delete plain.x, plain.x, JSON.stringify(plain), Object.keys(plain).join());
const arr = new Proxy([1, 2, 3], {});
arr.push(4);
print(arr.length, arr[3], arr.map((v) => v * 2).join(","), [...arr].join(""), arr.indexOf(3));

// Functions: typeof, a plain call, a method call, the apply trap, a proxy that is not callable.
function add(a, b) {
  return a + b + (this && this.bias ? this.bias : 0);
}
const callable = new Proxy(add, {});
const traced = new Proxy(add, {
  apply(t, thisArg, args) {
    return "applied " + args.length + ":" + t.apply(thisArg, args);
  },
});
const holder = { bias: 100, callable, traced };
print(typeof callable, typeof p, callable(1, 2), holder.callable(1, 2), traced(3, 4), holder.traced(3, 4), [1, 2].map(new Proxy((x) => x * 3, {})).join());
try {
  p();
} catch (e) {
  print(e instanceof TypeError);
}

// Reactive state the way a UI runtime writes it.
function reactive(obj, onChange) {
  return new Proxy(obj, {
    get: (t, k) => t[k],
    set: (t, k, v) => (onChange(k, t[k], v), (t[k] = v), true),
  });
}
const changes = [];
const state = reactive({ count: 0, items: [] }, (k, from, to) => changes.push(`${k}:${from}->${to}`));
for (let i = 0; i < 3; i++) state.count++;
state.count += 10;
state.name = "n";
state.items.push(1);
print(state.count, state.name, state.items.length, changes.join(" "));

// A falsy answer from set or deleteProperty is a TypeError (a module is strict code).
const frozen = new Proxy({}, { set: () => false, deleteProperty: () => false });
for (const f of [() => (frozen.x = 1), () => delete frozen.x]) {
  try {
    f();
    print("no error");
  } catch (e) {
    print(e instanceof TypeError);
  }
}

// Listing, prototypes, spreading, nesting.
class Base {
  hello() {
    return "hello " + this.who;
  }
}
const inst = new Proxy(new Base(), { get: (t, k, r) => (k === "who" ? "proxy" : t[k]) });
print(inst instanceof Base, inst.hello(), Object.getPrototypeOf(inst) === Base.prototype);
const src = new Proxy({ x: 1, y: 2 }, {});
const copy = { ...src, z: 3 };
let keys = "";
for (const k in src) keys += k;
print(JSON.stringify(copy), keys, Object.keys(src).length, Object.entries(src).join("|"));
const inner = new Proxy({ v: 1 }, { get: (t, k) => (k === "v" ? t.v + 1 : undefined) });
const outer = new Proxy(inner, { get: (t, k) => t[k] * 10 });
print(outer.v);
for (const bad of [() => new Proxy(1, {}), () => new Proxy({}, null), () => Proxy({}, {})]) {
  try {
    bad();
  } catch (e) {
    print(e instanceof TypeError);
  }
}

// Conversions of a proxy go through its `get` trap (Symbol.toPrimitive, then valueOf / toString).
const prim = new Proxy({}, { get: (t, k) => (k === Symbol.toPrimitive ? (hint) => (hint === "string" ? "str" : 7) : undefined) });
let counter = prim;
counter++;
print(+prim, prim + 1, `${prim}`, prim * 2, counter, prim > 6, [prim] + "");
const viaValueOf = new Proxy({}, { get: (t, k) => (k === "valueOf" ? () => 5 : undefined) });
print(viaValueOf + 1, viaValueOf * 2);
