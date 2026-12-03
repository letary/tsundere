// WeakMap and WeakSet: entries by object identity, invisible on their keys to every listing and
// copy, gone with their keys (the stats executors check that nothing is left at the end), and
// the TypeErrors of keys that cannot be held. No value here holds its own key: that would be a
// cycle, which the reference counts do not free.
const wm = new WeakMap();
const k1 = { name: "k1" };
const k2 = function named() {};
const k3 = new Map();
print(wm.set(k1, 1) === wm, wm.set(k2, "fn").set(k3, null).has(k3));
print(wm.get(k1), wm.get(k2), wm.get(k3), wm.get({}), wm.has({}), wm.has(k1));
wm.set(k1, 11);
print(wm.get(k1), wm.delete(k1), wm.delete(k1), wm.has(k1), wm.get(k1));
print(wm.get(1), wm.has("k1"), wm.delete(null), wm.get(undefined), wm.has(Symbol.for("x")));

// The entry is a property no program sees.
const key = { visible: 1 };
wm.set(key, { secret: true });
new WeakSet().add(key);
print(Object.keys(key).join(), JSON.stringify(key), Object.getOwnPropertySymbols(key).length, Object.entries(key).length);
const copy = { ...key };
const assigned = Object.assign({}, key);
const { visible, ...rest } = key;
let inKeys = "";
for (const p in key) inKeys += p;
print(Object.keys(copy).join(), Object.keys(assigned).join(), Object.keys(rest).length, inKeys, wm.has(copy), wm.get(key).secret);
print(key.hasOwnProperty("secret"), "secret" in key, Object.values(key).join());

// Two maps keep separate entries on the same key.
const wa = new WeakMap();
const wb = new WeakMap();
wa.set(key, "a");
wb.set(key, "b");
print(wa.get(key), wb.get(key), wa.delete(key), wa.has(key), wb.get(key));

// Entries die with their keys: many keys, each dropped after its entry was set.
const big = new WeakMap();
let kept = null;
for (let i = 0; i < 5000; i++) {
  const o = { i, payload: [i, i + 1] };
  big.set(o, { value: i * 2, list: [o.i] });
  if (i === 1234) kept = o;
}
print(big.get(kept).value, big.has(kept), big.has({ i: 1234 }));
// A key that outlives its WeakMap still frees its value with itself.
let survivor = { s: 1 };
(() => {
  const short = new WeakMap();
  short.set(survivor, ["held by the key"]);
})();
survivor = null;
print("survivor dropped");

// Constructors and iterables.
const e1 = {};
const e2 = {};
const fromList = new WeakMap([[e1, "one"], [e2, "two"]]);
print(fromList.get(e1), fromList.get(e2), new WeakMap(null).has(e1), new WeakMap(undefined).has(e1));
class Logged extends WeakMap {
  set(k, v) {
    print("set", v);
    return super.set(k, v);
  }
}
const lg = new Logged([[e1, "x"]]);
print(lg.get(e1), lg instanceof WeakMap, Object.prototype.toString.call(lg));

// WeakSet.
const ws = new WeakSet([e1]);
print(ws.has(e1), ws.has(e2), ws.add(e2) === ws, ws.has(e2), ws.delete(e2), ws.has(e2), ws.delete(e2), ws.has(5));
print(Object.prototype.toString.call(ws), WeakSet.name, WeakSet.length, WeakMap.length, WeakMap.prototype.set.length);

const attempt = (f) => {
  try {
    const r = f();
    print("ok", typeof r);
  } catch (e) {
    print(e.constructor.name + ":", e.message);
  }
};
attempt(() => WeakMap());
attempt(() => WeakSet());
attempt(() => wm.set(1, 2));
attempt(() => wm.set("s", 2));
attempt(() => wm.set(null, 2));
attempt(() => wm.set(Symbol.for("registered"), 2));
attempt(() => new WeakSet().add(true));
attempt(() => new WeakSet().add(Symbol.for("registered")));
attempt(() => new WeakMap([[1, 2]]));
attempt(() => new WeakMap([5]));
attempt(() => new WeakMap(5));
attempt(() => WeakMap.prototype.get.call({}, e1));
attempt(() => WeakMap.prototype.set.call(new WeakSet(), e1, 1));
attempt(() => WeakSet.prototype.has.call(new WeakMap(), e1));
attempt(() => WeakSet.prototype.add.call(5, e1));
