// Iterating a Map while it changes, by every way there is: an entry added during the walk is
// visited, one deleted before the walk reaches it is not, deleting the current entry is fine,
// `clear` ends the walk over what was there (what is added after it is visited), and an
// iterator that has said done stays done.
const make = () => new Map([["a", 1], ["b", 2], ["c", 3], ["d", 4]]);

let m = make();
let seen = [];
for (const [k, v] of m) {
  seen.push(k);
  if (k === "a") m.set("e", 5);
  if (k === "b") m.delete("c");
  if (k === "d") m.delete("d");
}
print("for..of", seen.join(), [...m.keys()].join());

m = make();
seen = [];
m.forEach((v, k, map) => {
  seen.push(k + v);
  if (map !== m) seen.push("wrong map");
  if (k === "a" && v === 1) {
    m.delete("a");
    m.set("a", 10);
  }
  if (k === "b") m.delete("d");
});
print("forEach", seen.join(), [...m.keys()].join());

// forEach's arguments and thisArg.
const ctx = { tag: "ctx" };
new Map([["k", "v"]]).forEach(function (v, k, map) {
  print(this.tag, v, k, map.size);
}, ctx);

m = make();
seen = [];
for (const k of m.keys()) {
  seen.push(k);
  if (k === "b") m.clear();
}
print("clear", seen.join(), m.size);

m = make();
seen = [];
for (const v of m.values()) {
  seen.push(v);
  if (v === 2) {
    m.clear();
    m.set("z", 26);
  }
}
print("clear then set", seen.join());

// A delete of every entry already visited, which leaves holes before the walk.
m = new Map();
for (let i = 0; i < 100; i++) m.set(i, i);
seen = [];
for (const [k] of m) {
  if (k < 50) {
    for (let j = 0; j <= k; j++) m.delete(j);
  }
  if (k % 10 === 0) seen.push(k);
}
print("deletes behind", seen.join(), m.size);

// Deletes ahead of the walk.
m = new Map();
for (let i = 0; i < 100; i++) m.set(i, i);
seen = [];
for (const [k] of m) {
  seen.push(k);
  for (let j = k + 1; j < k + 10; j++) m.delete(j);
}
print("deletes ahead", seen.join(), m.size);

// An entry deleted and added again during the walk is visited again, at the end.
m = new Map([[1, "x"], [2, "y"]]);
seen = [];
for (const [k] of m) {
  seen.push(k);
  if (seen.length < 6) {
    m.delete(k);
    m.set(k, "again");
  }
}
print("re-added", seen.join());

// The iterator objects.
m = make();
const it = m.entries();
print(Object.prototype.toString.call(it), it[Symbol.iterator]() === it, typeof it.next);
const proto = Object.getPrototypeOf(it);
print(proto === Object.getPrototypeOf(m.keys()), proto === Object.getPrototypeOf(new Map().values()));
print(Object.getPrototypeOf(proto) === Object.getPrototypeOf(Object.getPrototypeOf([].keys())), proto.hasOwnProperty("next"));
const r = it.next();
print(JSON.stringify(r), Object.keys(r).join(), Array.isArray(r.value));
it.next();
it.next();
it.next();
print(JSON.stringify(it.next()), JSON.stringify(it.next()));
m.set("later", 0);
print("done stays done", JSON.stringify(it.next()));
const k2 = m.keys();
k2.next();
m.clear();
m.set("after clear", 1);
print(JSON.stringify(k2.next()), JSON.stringify(k2.next()));
try {
  it.next.call({});
} catch (e) {
  print(e.constructor.name, e.message);
}
try {
  it.next.call(5);
} catch (e) {
  print(e.constructor.name, e.message);
}

// Consumers: spread, Array.from, destructuring, Object.fromEntries, a Map of a Map.
m = make();
print([...m.keys()].join(), Array.from(m.values()).join(), Array.from(m, ([k, v]) => k + v).join());
const [[k1, v1], second] = m;
print(k1, v1, second.join());
print(JSON.stringify(Object.fromEntries(m)), new Map(m).size, new Map(m.entries()).get("d"));
print(Array.from(m.keys()).length, [...m.entries()].length, [...m][3].join());

// A walk left early (break) and one that throws.
seen = [];
for (const [k] of m) {
  seen.push(k);
  if (k === "b") break;
}
print("break", seen.join());
try {
  m.forEach((v, k) => {
    if (k === "c") throw new Error("stop at " + k);
  });
} catch (e) {
  print(e.message);
}
try {
  m.forEach(5);
} catch (e) {
  print(e.message);
}
