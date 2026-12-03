// Map: the constructor, the methods and their results, the order of entries after deletes and
// re-adds, the size accessor, the properties of the constructor and the prototype.
const m = new Map();
print(m.size, m.get("a"), m.has("a"), m.delete("a"));
print(m.set("a", 1) === m, m.set("b", 2).set("c", 3).size);
print(m.get("a"), m.get("b"), m.get("c"), m.has("b"), m.has("d"));
m.set("a", 10);
print([...m.keys()].join(), [...m.values()].join(), m.size);
print(m.delete("a"), m.delete("a"), m.size, [...m.keys()].join());
m.set("a", 11);
print([...m].join(" | "));
m.set("b", 22);
print([...m.entries()].map(([k, v]) => k + "=" + v).join());
print(m.clear(), m.size, [...m].length, m.get("b"));
m.set("x", 1);
print(m.size, [...m.keys()].join());

// Values of every kind; get of a missing key is undefined.
const v = new Map([["u", undefined], ["n", null], ["o", { k: 1 }], ["f", () => 7]]);
print(v.size, v.has("u"), v.get("u"), v.get("n"), v.get("o").k, v.get("f")());

// The constructor's argument: an iterable of entries, null and undefined for none.
print(new Map(null).size, new Map(undefined).size, new Map([]).size);
print([...new Map([[1, "a"], [2, "b"], [1, "c"]])].join(" | "));
print(new Map(new Map([["k", "v"]])).get("k"));
print(new Map([["x", 1, "ignored"], ["y"]]).get("y"), new Map([["only"]]).has("only"));
function* gen() {
  yield ["g1", 1];
  yield ["g2", 2];
}
print([...new Map(gen()).keys()].join());
// An entry is any object, read as `0` and `1`.
print(new Map([{ 0: "k", 1: "v" }]).get("k"), new Map([{ length: 0 }]).has(undefined));

// The size accessor.
print("size" in m, m.hasOwnProperty("size"), "size" in Map.prototype);
try {
  Map.prototype.size;
} catch (e) {
  print(e.message);
}
try {
  m.size = 5;
} catch (e) {
  print(e.constructor.name, e.message);
}
class Sized extends Map {
  get size() {
    return "own " + super.size;
  }
}
print(m.size, Object.keys(m).length, new Sized([[1, 1]]).size);

// The constructor and the prototype.
print(typeof Map, Map.name, Map.length, Map.prototype.constructor === Map, m instanceof Map);
print(Map.prototype.get.length, Map.prototype.set.length, Map.prototype.forEach.length, Map.prototype.has.name);
print(Map.prototype[Symbol.iterator] === Map.prototype.entries, Map.prototype[Symbol.iterator].name);
print(String(m), Object.prototype.toString.call(m), m[Symbol.toStringTag], Object.keys(m).length);
print(JSON.stringify(m), JSON.stringify({ m, list: [new Map([[1, 2]])] }));
print(Object.keys(Map.prototype).length, Map.groupBy.length, Map.groupBy.name);
const plain = new Map([["toString", 1], ["__proto__", 2], ["constructor", 3]]);
print(plain.get("toString"), plain.get("__proto__"), plain.get("constructor"), plain.size);
