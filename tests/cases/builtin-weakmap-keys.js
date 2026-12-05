// A WeakMap's key and a WeakSet's value may be an object of any kind: an array, a typed array,
// a proxy (its own entry, not its target's), a function, or a symbol no registry made. The entry
// is no property any program sees: the key's own keys, its JSON and its elements are unchanged.
const wm = new WeakMap();
const a = [1, 2];
const t = new Uint8Array(2);
const target = {};
const p = new Proxy(target, {});
const f = () => 1;
const s = Symbol("s");
for (const k of [a, t, p, f, s]) wm.set(k, typeof k);
print(wm.get(a), wm.has([1, 2]), wm.get(t), wm.get(p), wm.has(target), wm.get(f), wm.get(s));
print(Object.keys(a).join(), JSON.stringify(a), a.length, Reflect.ownKeys(a).join(), Object.keys(t).join(), Reflect.ownKeys(p).length);
print(wm.delete(a), wm.has(a), wm.delete(a), wm.get(a));
const ws = new WeakSet([a, t]);
print(ws.has(a), ws.has(t), ws.has(p), ws.delete(t), ws.has(t));
const frozen = Object.freeze([3]);
wm.set(frozen, "frozen");
print(wm.get(frozen), Object.isFrozen(frozen));
try {
  wm.set(Symbol.for("registered"), 1);
} catch (e) {
  print(e.name);
}
