// `for..of` (and spread, patterns, `yield*`, a builtin's iteration) over a map, a set or one of
// their iterators, which the VM steps itself while the iterator's `next` is the realm's
// (interp/collections.rs): no `next` call, no result object, the iterator object the program's
// all the same. Order and changes during the walk, leaving it (break, return, throw), nested
// walks of one map, an iterator the program holds, a generator and an async function that hold a
// walk across a suspension, `next` replaced (before a walk and during one), `return` added to the
// iterators' prototype, subclasses with their own iteration.
const make = () => new Map([["a", 1], ["b", 2], ["c", 3], ["d", 4]]);
const pairs = (m) => [...m].map(([k, v]) => k + v).join();

// The three kinds and the map itself, with changes during each walk.
let m = make();
let seen = [];
for (const v of m.values()) {
  seen.push(v);
  if (v === 1) m.set("e", 5);
  if (v === 2) m.delete("c");
  if (v === 4) m.delete("a");
}
print("values", seen.join(), pairs(m));
m = make();
seen = [];
for (const k of m.keys()) {
  seen.push(k);
  if (k === "b" && m.get("b") === 2) {
    // Deleted and added again: visited again, at the end.
    m.delete("b");
    m.set("b", 20);
  }
}
print("keys", seen.join(), pairs(m));
m = make();
seen = [];
for (const [k, v] of m) {
  seen.push(k + v);
  if (k === "a") m.clear();
  if (k === "x") m.set("y", 25);
  if (seen.length === 1) m.set("x", 24);
}
print("entries", seen.join(), pairs(m));
m = make();
seen = [];
for (const e of m.entries()) {
  seen.push(Array.isArray(e) && e.length === 2 ? e.join(":") : "?");
  e[1] = "changed";
}
print("entries()", seen.join(), pairs(m));
// Many deletes during the walk: the table compacts under it.
m = new Map();
for (let i = 0; i < 200; i++) m.set(i, i);
seen = [];
for (const [k] of m) {
  if (k % 25 === 0) seen.push(k);
  if (k < 100) for (let j = k; j < k + 3; j++) m.delete(j);
  if (k === 150) for (let j = 151; j < 190; j++) m.delete(j);
  if (k === 199) m.set(1000, 0);
}
print("compacted", seen.join(), m.size, [...m.keys()].slice(0, 5).join());

// Leaving the walk: break, return, throw; the iterator object is not reused by the next walk.
m = make();
seen = [];
for (const v of m.values()) {
  seen.push(v);
  if (v === 2) break;
}
const firstTwo = (map) => {
  for (const [k] of map) if (k === "b") return k;
  return "none";
};
try {
  for (const k of m.keys()) {
    seen.push(k);
    if (k === "c") throw new Error("thrown at " + k);
  }
} catch (e) {
  seen.push(e.message);
}
print("left", seen.join(), firstTwo(m), firstTwo(new Map()));

// Nested walks of one map, and the same iterator in two places.
m = make();
seen = [];
for (const [k] of m) {
  for (const v of m.values()) seen.push(k + v);
  if (k === "b") break;
}
print("nested", seen.join());
const shared = m.keys();
seen = [];
for (const a of shared) {
  for (const b of shared) {
    seen.push(a + b);
    break;
  }
}
print("shared", seen.join());

// An iterator the program holds: the loop and `next` share its place.
m = make();
let it = m.values();
print(JSON.stringify(it.next()));
seen = [];
for (const v of it) {
  seen.push(v);
  if (v === 3) break;
}
print("held", seen.join(), JSON.stringify(it.next()), JSON.stringify(it.next()), JSON.stringify(it.next()));
it = m.entries();
seen = [];
for (const [k, v] of it) seen.push(k + v + ":" + JSON.stringify(it.next().value));
print("next inside", seen.join());
it = m.keys();
for (const k of it) if (k === "b") break;
m.set("late", 0);
print("rest", [...it].join(), JSON.stringify(it.next()));
it = new Set([1, 2]).values();
for (const v of it) {
}
print("done", JSON.stringify(it.next()), [...it].length);

// Spread, patterns, Array.from, a map and a set made from one, Object.fromEntries.
m = make();
const [p, q, ...others] = m;
const [k0, k1] = m.keys();
print(p.join(), q.join(), others.length, k0, k1, [...m.values()].join(), Array.from(m.keys()).join());
print(new Map(m).get("c"), [...new Set(m.values())].join(), JSON.stringify(Object.fromEntries(m.entries())), Math.max(...m.values()));

// A generator holding the walk across its yields; one closed early; one left suspended.
function* walk(map) {
  for (const [k, v] of map) yield k + v;
}
m = make();
let g = walk(m);
seen = [g.next().value, g.next().value];
m.set("f", 6);
m.delete("c");
for (const x of g) seen.push(x);
print("generator", seen.join());
g = walk(m);
g.next();
print("closed", JSON.stringify(g.return("r")), JSON.stringify(g.next()));
g = walk(m);
g.next();
g = null;
function* delegate(map) {
  const r = yield* map.values();
  return "inner gave " + r;
}
const d = delegate(make());
seen = [];
for (let r = d.next("ignored"); ; r = d.next("sent")) {
  seen.push(JSON.stringify(r));
  if (r.done) break;
}
print("yield*", seen.join(" "));
const dt = delegate(make());
dt.next();
try {
  dt.throw(new Error("into yield*"));
} catch (e) {
  // (V8's message ends with a period, this engine's does not.)
  print("throw into yield*", e.constructor.name, e.message.startsWith("The iterator does not provide a 'throw' method"));
}
const dr = delegate(make());
dr.next();
print("return into yield*", JSON.stringify(dr.return(7)), JSON.stringify(dr.next()));

// An async function holding the walk across awaits.
async function slow(map) {
  const out = [];
  for (const [k, v] of map) {
    out.push(k + v);
    await null;
    if (k === "a") map.set("z", 26);
    if (k === "b") map.delete("c");
  }
  return out.join();
}
slow(make()).then((v) => print("async", v));

// Sets.
let s = new Set([1, 2, 3]);
seen = [];
for (const v of s) {
  seen.push(v);
  if (v === 1) s.add(4);
  if (v === 2) s.delete(3);
}
for (const [a, b] of new Set(["x", "y"]).entries()) seen.push(a + b);
for (const v of new Set(["k"]).keys()) seen.push(v);
s = new Set(["p", "q"]);
for (const v of s) {
  seen.push(v);
  s.clear();
  if (v === "p") s.add("r");
}
print("set", seen.join(), [...s].join());

// `next` replaced on %MapIteratorPrototype% and %SetIteratorPrototype%: every walk that starts
// afterwards calls it; one that started before keeps the `next` it read.
const mapIterProto = Object.getPrototypeOf(new Map().values());
const setIterProto = Object.getPrototypeOf(new Set().values());
const mapNext = mapIterProto.next;
const setNext = setIterProto.next;
let nextCalls = 0;
m = make();
seen = [];
for (const v of m.values()) {
  seen.push(v);
  if (v === 1) {
    mapIterProto.next = function () {
      nextCalls++;
      const r = mapNext.call(this);
      if (!r.done) r.value = Array.isArray(r.value) ? r.value.join("=") : "<" + r.value + ">";
      return r;
    };
  }
}
print("replaced during", seen.join(), nextCalls);
setIterProto.next = function () {
  nextCalls++;
  const r = setNext.call(this);
  return r.done ? r : { value: "set " + r.value, done: false };
};
seen = [];
for (const v of m.values()) seen.push(v);
for (const e of m) seen.push(e);
for (const v of new Set([1, 2])) seen.push(v);
print("replaced", seen.join(), [...m.keys()].join(), Array.from(new Set([9])).join(), nextCalls);
mapIterProto.next = mapNext;
setIterProto.next = setNext;
print("restored", [...m.values()].join(), [...new Set([1])].join());

// `return` given to the iterators: called when a walk is left early, not when it ends.
const iterProto = Object.getPrototypeOf(mapIterProto);
let returns = [];
mapIterProto.return = function () {
  returns.push("map return " + (this instanceof Object));
  return {};
};
iterProto.return = function () {
  returns.push("iterator return");
  return {};
};
for (const v of make().values()) if (v === 2) break;
for (const v of make().values()) {
}
try {
  // Not `[k]`: an array pattern closes the pair's own iterator, which the VM walks itself and does
  // not close (iter-array-next-replaced.js).
  for (const e of make()) if (e[0] === "b") throw new Error("x");
} catch (e) {}
for (const v of new Set([1, 2])) break;
const [only] = make().keys();
print("return", returns.join(", "), only);
delete mapIterProto.return;
delete iterProto.return;

// Subclasses whose iteration is their own, and one that inherits it.
class Extra extends Map {
  *[Symbol.iterator]() {
    yield* super.entries();
    yield ["extra", 0];
  }
}
class OwnValues extends Map {
  values() {
    return ["own"][Symbol.iterator]();
  }
}
class Inherits extends Map {}
const ex = new Extra([["a", 1]]);
const ov = new OwnValues([["a", 1]]);
const inh = new Inherits([["a", 1], ["b", 2]]);
seen = [];
for (const [k, v] of ex) seen.push(k + v);
for (const v of ov.values()) seen.push(v);
for (const [k, v] of ov) seen.push(k + v);
for (const [k, v] of inh) seen.push(k + v);
print("subclasses", seen.join());
// An iterable whose `[Symbol.iterator]` gives a map's iterator through a function of its own.
const wrapper = { [Symbol.iterator]: () => make().keys() };
print("wrapper", [...wrapper].join());
