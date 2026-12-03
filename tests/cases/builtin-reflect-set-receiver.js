// Reflect.set with a receiver other than the target: OrdinarySet. A data property found on the
// target's chain (or none) is written to the receiver, as its own; a setter runs with the
// receiver; a read-only property, an accessor without a setter, a receiver that is no object or
// whose own property refuses answer false.
const target = { a: 1, set s(v) { this.seen = v; } };
const receiver = {};
print(Reflect.set(target, "a", 2, receiver), target.a, receiver.a, Object.keys(receiver).join());
print(Reflect.set(target, "s", 3, receiver), receiver.seen, target.seen);
print(Reflect.set(target, "fresh", 4, receiver), "fresh" in target, receiver.fresh);
const inherited = Object.create({ p: "proto" });
const r2 = {};
print(Reflect.set(inherited, "p", "own", r2), r2.p, Object.getPrototypeOf(inherited).p);
print(Reflect.set(Object.freeze({ z: 1 }), "z", 2, {}));
print(Reflect.set({ get g() { return 1; } }, "g", 2, {}));
print(Reflect.set({}, "k", 1, 5), Reflect.set({}, "k", 1, "string"));
const ro = {};
Object.defineProperty(ro, "x", { value: 1, writable: false, configurable: true });
print(Reflect.set({ x: 0 }, "x", 2, ro), ro.x);
const acc = {};
Object.defineProperty(acc, "y", { get() { return 1; }, configurable: true });
print(Reflect.set({ y: 0 }, "y", 2, acc), acc.y);
const sym = Symbol("k");
const r3 = {};
print(Reflect.set({}, sym, "by symbol", r3), r3[sym]);
const sealed = Object.preventExtensions({});
print(Reflect.set({}, "n", 1, sealed), Object.keys(sealed).length);
const kept = { w: 1 };
print(Reflect.set({ w: 0 }, "w", 9, kept), kept.w, Object.getOwnPropertyDescriptor(kept, "w").enumerable);
