// Symbol-keyed properties where JS lists or copies keys: Object.getOwnPropertySymbols lists
// them in the order they were added (enumerable or not); spread, an object pattern's rest and
// Object.assign copy the enumerable ones after the string keys; Object.keys, for..in and JSON
// leave them out, and JSON.stringify treats a symbol value as undefined.
const show = (syms) => syms.map((s) => s.description).join(",");
const a = Symbol("a");
const b = Symbol("b");
const c = Symbol("c");

// --- listing
const o = { [b]: 1, x: 2, [a]: 3, 1: "one" };
o[c] = 4;
print(show(Object.getOwnPropertySymbols(o)), Object.keys(o).join(), Object.getOwnPropertySymbols({}).length);
let seen = [];
for (const k in o) seen.push(k);
print(seen.join(), JSON.stringify(o), Object.values(o).join(), Object.entries(o).length);
delete o[b];
o[b] = 5;
print(show(Object.getOwnPropertySymbols(o)), o[b]);
class K {
  static [a]() {}
  [b]() {}
  get [c]() {
    return "getter";
  }
}
print(show(Object.getOwnPropertySymbols(K)), show(Object.getOwnPropertySymbols(K.prototype)), new K()[c]);
print(Object.getOwnPropertySymbols(K.prototype).length, K.prototype.propertyIsEnumerable(b), Object.getOwnPropertySymbols(new K()).length);
print(Object.getOwnPropertySymbols("str").length, Object.getOwnPropertySymbols(5).length, Object.getOwnPropertySymbols([1, 2]).length);
print(Object.getOwnPropertySymbols(function () {}).length, Object.getOwnPropertySymbols.length, Object.getOwnPropertySymbols.name);
try {
  Object.getOwnPropertySymbols(null);
} catch (e) {
  print(e.name, e.message);
}
// The realm's own symbol-keyed properties.
print(Object.getOwnPropertySymbols(Array.prototype).includes(Symbol.iterator), Object.getOwnPropertySymbols(Math).map(String).join());
print(Object.getOwnPropertySymbols(String.prototype).map(String).join(), Object.getOwnPropertySymbols(Symbol.prototype).map(String).sort().join());
// An iterator's state is not among its keys.
const it = [1, 2].values();
it.next();
print(Object.getOwnPropertySymbols(it).length, Object.keys(it).length, JSON.stringify(it), JSON.stringify({ ...it }));

// --- copies
const src = { [a]: "A", p: 1, [b]: "B" };
const spread = { ...src };
print(show(Object.getOwnPropertySymbols(spread)), spread[a], spread[b], Object.keys(spread).join());
const { [a]: taken, ...rest } = src;
print(taken, show(Object.getOwnPropertySymbols(rest)), rest[b], rest.p, rest[a]);
const assigned = Object.assign({ q: 0 }, src, { [c]: "C" });
print(show(Object.getOwnPropertySymbols(assigned)), assigned[c], Object.keys(assigned).join());
// Object.assign runs the getters in key order: the string keys, then the symbols. (So does a
// spread in the spec and here; V8's spread runs them in the order the properties were added,
// which is why only its values are printed.)
const order = [];
const getters = {
  get [a]() {
    order.push("sym a");
    return 1;
  },
  get s() {
    order.push("s");
    return 2;
  },
  get [b]() {
    order.push("sym b");
    return 3;
  },
};
const copied = { ...getters };
order.length = 0;
Object.assign({}, getters);
print(order.join(" | "), copied[a] + copied[b] + copied.s, show(Object.getOwnPropertySymbols(copied)));
// A hidden (class) symbol-keyed method is not copied; a setter on the target runs for assign.
const target = {
  set [a](v) {
    order.length = 0;
    order.push("setter " + v);
  },
};
Object.assign(target, { [a]: "via assign" });
print({ ...new K() }[b], Object.getOwnPropertySymbols({ ...K.prototype }).length, order.join());

// --- JSON
const sym = Symbol("v");
print(JSON.stringify({ k: sym, [sym]: 1, arr: [sym, 1], n: null }), JSON.stringify(sym), JSON.stringify([sym]));
print(JSON.stringify({ a: 1 }, (k, v) => (k === "a" ? Symbol("r") : v)), JSON.stringify({ a: 1, b: 2 }, ["a", sym, "b"]));
print(JSON.stringify({ toJSON: () => sym }), JSON.stringify({ x: { toJSON: () => sym } }), JSON.stringify(Object.assign({}, src)));
