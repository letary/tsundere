// @engine: what this engine's arrays cannot hold is a TypeError that says so, where node defines it.
// An array's elements are writable, enumerable and configurable data properties, and its
// `length` is writable unless the whole array is frozen (descriptor.rs): a definition that would
// change that throws, and the array stays as it was. The program goes on after it.
const t = (what, f) => {
  try {
    print(what, "defined", f());
  } catch (e) {
    print(what, e.name, e.message);
  }
};
const a = [1, 2, 3];
t("getter", () => Object.defineProperty(a, 0, { get: () => 9 }).length);
t("setter past the end", () => Object.defineProperty(a, 5, { set: (v) => v }).length);
t("read-only element", () => Object.defineProperty(a, 1, { value: 7, writable: false }).length);
t("hidden element", () => Object.defineProperty(a, 1, { enumerable: false }).length);
t("new element, attributes left out", () => Object.defineProperty(a, 3, { value: 4 }).length);
t("read-only length", () => Object.defineProperty(a, "length", { value: 2, writable: false }).length);
t("Reflect.defineProperty", () => Reflect.defineProperty(a, 0, { get: () => 9 }));
print(a.join(), a.length, Object.isFrozen(a));
// What it does support: the default attributes, and a whole array frozen.
Object.defineProperty(a, 4, { value: 5, writable: true, enumerable: true, configurable: true });
print(a.length, a[3], a[4], 3 in a);
Object.freeze(a);
t("length of a frozen array", () => Object.defineProperty(a, "length", { writable: false }).length);
