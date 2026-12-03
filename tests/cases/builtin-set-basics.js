// Set: add / has / delete / clear / size, insertion order after deletes, the iterators (keys is
// values), forEach, mutation during iteration, and Map.groupBy.
const s = new Set();
print(s.size, s.has(1), s.delete(1), s.add(1) === s, s.add(2).add(1).size);
s.add("a").add(NaN).add(NaN).add(-0).add(0);
print(s.size, [...s].join(), s.has(NaN), s.has(0), s.has("1"));
print(s.delete(2), s.delete(2), [...s].join());
s.add(2);
print([...s.values()].join(), [...s.keys()].join(), [...s.entries()].map((e) => e.join(":")).join());
print(s.clear(), s.size, [...s].length);

print(Set.prototype.keys === Set.prototype.values, Set.prototype[Symbol.iterator] === Set.prototype.values, Set.prototype.keys.name);
print(Set.name, Set.length, Set.prototype.add.length, Object.prototype.toString.call(new Set()), JSON.stringify(new Set([1])));
const it = new Set([1]).values();
print(Object.prototype.toString.call(it), it[Symbol.iterator]() === it, Object.getPrototypeOf(it) === Object.getPrototypeOf(new Set().entries()));
print(Object.getPrototypeOf(Object.getPrototypeOf(it)) === Object.getPrototypeOf(Object.getPrototypeOf([].values())));
print(JSON.stringify(it.next()), JSON.stringify(it.next()), JSON.stringify(it.next()));

// From iterables of all kinds.
print(new Set("hello").size, [...new Set("hello")].join(""), new Set([..."aab"]).size, new Set(new Set([1, 2])).size);
print([...new Set(new Map([[1, 2]]))].map((e) => e.join("/")).join(), new Set(null).size);
function* gen() {
  yield 3;
  yield 1;
  yield 3;
}
print([...new Set(gen())].join());

// Mutation during the walks.
let t = new Set([1, 2, 3, 4]);
let seen = [];
for (const v of t) {
  seen.push(v);
  if (v === 1) t.add(5);
  if (v === 2) t.delete(3);
  if (v === 4) t.delete(4);
}
print("for..of", seen.join(), [...t].join());
t = new Set([1, 2, 3]);
seen = [];
t.forEach(function (v, w, set) {
  seen.push(v + "=" + w + (set === t) + this.x);
  if (v === 1) {
    t.delete(1);
    t.add(1);
  }
  if (v === 3) t.clear();
}, { x: "!" });
print("forEach", seen.join(), t.size);
t = new Set([1, 2, 3]);
seen = [];
for (const [a, b] of t.entries()) {
  seen.push(a + b);
  if (a === 2) {
    t.clear();
    t.add(9);
  }
}
print("entries", seen.join());
try {
  t.forEach("nope");
} catch (e) {
  print(e.message);
}

// Map.groupBy: keys compared by SameValueZero, -0 as +0, in order of first appearance.
const g = Map.groupBy([1, 2, 3, 4, 5, 6, 7], (x, i) => (x % 3 === 0 ? "three" : x % 2 === 0 ? -0 : NaN));
print(g instanceof Map, g.size, [...g.keys()].map(String).join(), 1 / [...g.keys()][1]);
print(g.get(NaN).join(), g.get(0).join(), g.get("three").join());
const objKey = {};
const byObject = Map.groupBy("abcab", (c, i) => (c === "a" ? objKey : i % 2));
print(byObject.size, byObject.get(objKey).join(), byObject.get(0).join(), byObject.get(1).join());
const indices = [];
Map.groupBy(new Set(["x", "y"]), (v, i) => indices.push(v + i));
print(indices.join());
for (const bad of [() => Map.groupBy(null, (x) => x), () => Map.groupBy([1], 5), () => Map.groupBy(5, (x) => x)]) {
  try {
    bad();
  } catch (e) {
    print(e.constructor.name, e.message);
  }
}
try {
  Map.groupBy([1, 2], (x) => {
    if (x === 2) throw new Error("callback threw");
    return x;
  });
} catch (e) {
  print(e.message);
}
