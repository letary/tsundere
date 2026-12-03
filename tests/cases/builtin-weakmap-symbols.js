// A symbol no registry made can be a WeakMap key and a WeakSet value (CanBeHeldWeakly); one of
// `Symbol.for`'s cannot. Each collection keeps its own entries for symbols.
const s1 = Symbol("a");
const s2 = Symbol("b");
const wm = new WeakMap([[s1, 1]]);
print(wm.set(s2, 2) === wm, wm.get(s1), wm.get(s2), wm.has(Symbol("a")));
wm.set(s1, 3);
print(wm.get(s1), wm.delete(s1), wm.has(s1), wm.get(s1), wm.delete(s1));
const other = new WeakMap();
print(other.has(s2), other.get(s2));
for (const bad of [Symbol.for("registered"), 1, "s", null]) {
  try {
    wm.set(bad, 1);
  } catch (e) {
    print("set", typeof bad, e.constructor.name);
  }
}
print(wm.has(Symbol.for("registered")), wm.delete(5));
const ws = new WeakSet([s1, s1]);
print(ws.has(s1), ws.add(s2) === ws, ws.has(s2), ws.delete(s1), ws.has(s1), ws.delete(s1));
ws.add(Symbol.iterator);
print(ws.has(Symbol.iterator));
try {
  ws.add(Symbol.for("registered"));
} catch (e) {
  print("add", e.constructor.name);
}
// Objects as before, beside the symbols.
const o = {};
wm.set(o, "object");
ws.add(o);
print(wm.get(o), ws.has(o), wm.get(s2));
