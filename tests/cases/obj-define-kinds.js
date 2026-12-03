// Properties that are no slot, as getOwnPropertyDescriptor, getOwnPropertyNames and
// defineProperty see them: a function's `length`, `name` and `prototype`, an array's elements
// and `length`, a typed array's elements, a string's units and `length`; the definitions JS
// accepts on them (those that change nothing, or what the attributes allow) and the TypeErrors
// of the others.
const t = (f) => {
  try {
    const r = f();
    return (typeof r === "object" && r !== null) || typeof r === "function" ? "obj" : String(r);
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
const desc = (o, k) => {
  const d = Object.getOwnPropertyDescriptor(o, k);
  if (d === undefined) return "undefined";
  return Object.keys(d)
    .map((f) => f[0] + "=" + (typeof d[f] === "function" ? "fn" : typeof d[f] === "object" && d[f] !== null ? "obj" : String(d[f])))
    .join(",");
};
const names = (o) => JSON.stringify(Object.getOwnPropertyNames(o));

// Functions.
function plain(a, b, c = 1) {}
print(desc(plain, "length"), desc(plain, "name"), desc(plain, "prototype"), names(plain));
const arrow = (x) => x;
print(desc(arrow, "length"), desc(arrow, "name"), desc(arrow, "prototype"), names(arrow));
class C {
  static s() {}
  m() {}
}
print(desc(C, "prototype"), desc(C, "s"), names(C), names(C.prototype), desc(C.prototype, "constructor"));
function* gen() {}
print(desc(gen, "prototype"), names(gen));
print(desc(Math.max, "length"), desc(Math.max, "name"), desc(Math.max, "prototype"), names(Math.max));
print(desc(Array, "prototype"), desc(Array, "isArray"), names(Array).includes("isArray"), names(Array).startsWith('["length","name","prototype"'));
const bound = plain.bind(null, 1);
print(desc(bound, "length"), desc(bound, "name"), names(bound));
// `length` and `name` are configurable: redefined, they read as defined.
function f2(a) {}
Object.defineProperty(f2, "name", { value: "renamed" });
Object.defineProperty(f2, "length", { value: 9, writable: true });
f2.length = 10;
print(f2.name, f2.length, desc(f2, "name"), desc(f2, "length"), names(f2));
// A function's own properties come after `length`, `name` and `prototype`.
function f3() {}
f3.extra = 1;
f3[0] = "zero";
print(names(f3), Object.keys(f3).join());
// A constructor's `prototype` is writable but not configurable; a class's is neither.
function f4() {}
print(t(() => Object.defineProperty(f4, "prototype", { value: 1 })), f4.prototype, t(() => Object.defineProperty(f4, "prototype", { enumerable: true })));
// (Of a function, V8's message quotes its source, which the engine does not keep.)
print(t(() => Object.defineProperty(C, "prototype", { value: {} })), t(() => Object.defineProperty(C, "prototype", { value: C.prototype })), t(() => delete C.prototype).split(" of ")[0]);
print(t(() => Object.defineProperty(Array, "prototype", { value: 1 })), t(() => Object.defineProperty(Array, "prototype", { writable: false })), Array.prototype === Object.getPrototypeOf([]));
// Statics of a builtin are configurable and writable.
const isArray = Array.isArray;
Object.defineProperty(Array, "isArray", { value: () => "replaced" });
print(Array.isArray([]), desc(Array, "isArray"));
Object.defineProperty(Array, "isArray", { value: isArray });
print(Array.isArray([]));

// Arrays.
const arr = [10, 20];
print(desc(arr, 0), desc(arr, "1"), desc(arr, 2), desc(arr, "length"), names(arr));
Object.defineProperty(arr, 0, { value: 11 });
Object.defineProperty(arr, "1", { value: 21, writable: true, enumerable: true, configurable: true });
Object.defineProperty(arr, 2, { value: 30, writable: true, enumerable: true, configurable: true });
print(arr.join(), arr.length);
Object.defineProperty(arr, "length", { value: 2 });
print(arr.join(), arr.length, t(() => Object.defineProperty(arr, "length", { value: -1 })));
print(t(() => Object.defineProperty(arr, "length", { enumerable: true })), t(() => Object.defineProperty(arr, "length", { configurable: true })), t(() => Object.defineProperty(arr, "length", { get() {} })));
Object.defineProperty(arr, "label", { value: "named", enumerable: true });
print(arr.label, desc(arr, "label"), names(arr), Object.keys(arr).join(), t(() => (arr.label = 1)), t(() => delete arr.label));
print(Object.isExtensible(arr), Object.isSealed(arr), Object.isFrozen(arr), Object.isFrozen([]));

// Typed arrays: their elements, and the names on their prototype.
const ta = new Uint8Array([1, 2]);
print(desc(ta, 0), desc(ta, 2), desc(ta, "length"), names(ta), Object.keys(ta).join());
Object.defineProperty(ta, 0, { value: 300 });
Object.defineProperty(ta, "1", { value: 7, writable: true, enumerable: true, configurable: true });
print(ta.join());
print(t(() => Object.defineProperty(ta, 0, { writable: false })), t(() => Object.defineProperty(ta, 0, { enumerable: false })), t(() => Object.defineProperty(ta, 0, { configurable: false })));
print(t(() => Object.defineProperty(ta, 0, { get() {} })), t(() => Object.defineProperty(ta, 5, { value: 1 })), t(() => Object.defineProperty(ta, "x", { value: 1, enumerable: true })), names(ta));
print(t(() => (ta.length = 1)), ta.x, Object.keys(ta).join());

// Strings: their units and `length`, read-only.
print(desc("ab", 0), desc("ab", "1"), desc("ab", 2), desc("ab", "length"), desc("ab", "slice"), names("ab"), names(""));
print(desc(5, "x"), names(5), names(true));

// Plain objects: all own string keys, hidden ones included, integers first.
const o = { b: 1, 2: "two", a: 2, 1: "one" };
Object.defineProperty(o, "hidden", { value: 1 });
o[Symbol("s")] = 1;
print(names(o), Object.keys(o).join());
const big = {};
for (let i = 0; i < 70; i++) big["p" + i] = i;
delete big.p3;
Object.defineProperty(big, "p4", { enumerable: false });
print(Object.getOwnPropertyNames(big).length, Object.keys(big).length, desc(big, "p4"), desc(big, "p3"));
print(names(Object.create(null)), t(() => Object.getOwnPropertyNames(null)), Object.getOwnPropertyNames.length);
