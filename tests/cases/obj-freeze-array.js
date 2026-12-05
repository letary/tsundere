// @skip: unsupported: an array's `length` made read-only on its own, and an element given attributes other than writable, enumerable and configurable, are a TypeError that says so (unsupported-array-element.js), where node defines them: the program stops at the first (freezing, sealing and preventExtensions of a whole array are in arr-frozen.js); all executors
// Arrays closed to each level: writes to elements and `length`, adds, deletes, `push`.
const t = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
const levels = (o) => [Object.isExtensible(o), Object.isSealed(o), Object.isFrozen(o)].join("/");
const f = Object.freeze([1, 2]);
print(levels(f), t(() => (f[0] = 9)), t(() => (f[2] = 3)), t(() => f.push(3)), t(() => (f.length = 0)), f.join());
const s = Object.seal([1, 2]);
s[0] = 5;
print(levels(s), t(() => s.push(3)), t(() => s.pop()), s.join());
const p = Object.preventExtensions([1, 2]);
p.length = 1;
print(levels(p), t(() => p.push(3)), p.join());
const r = [1, 2, 3];
Object.defineProperty(r, "length", { writable: false });
print(t(() => r.push(4)), t(() => (r.length = 1)), r.length);
const e = [1];
Object.defineProperty(e, 0, { writable: false });
print(t(() => (e[0] = 2)), e[0]);
