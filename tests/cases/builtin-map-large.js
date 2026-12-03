// Maps and Sets of thousands of entries with deletes among them: the table grows, its holes are
// squeezed out (also under a walk in progress), and order and lookups survive both.
const N = 20000;

// Integer keys: fill, delete every other, look everything up, add back, check the order.
const m = new Map();
for (let i = 0; i < N; i++) m.set(i, i * 2);
let sum = 0;
for (let i = 0; i < N; i++) sum += m.get(i);
print("filled", m.size, sum);
for (let i = 0; i < N; i += 2) m.delete(i);
let hits = 0;
for (let i = 0; i < N; i++) if (m.has(i)) hits++;
print("halved", m.size, hits, m.get(1), m.get(2), m.get(N - 1));
for (let i = 0; i < N; i += 2) m.set(i, -i);
let order = 0;
let pos = 0;
for (const [k] of m) order = (order * 31 + k + pos++) % 1000003;
print("re-added", m.size, order, [...m.keys()].slice(0, 3).join(), [...m.keys()].slice(-3).join());

// A queue: each step adds one entry and deletes the oldest.
const q = new Map();
let head = 0;
for (let i = 0; i < 3 * N; i++) {
  q.set("q" + i, i);
  if (q.size > 100) q.delete("q" + head++);
}
let qsum = 0;
for (const v of q.values()) qsum += v;
print("queue", q.size, head, qsum, q.has("q" + (head - 1)), q.has("q" + head), [...q.keys()][0]);

// String keys, a third of them deleted, every one looked up.
const s = new Map();
for (let i = 0; i < N; i++) s.set("key" + i, i);
for (let i = 0; i < N; i += 3) s.delete("key" + i);
let ssum = 0;
let missing = 0;
for (let i = 0; i < N; i++) {
  const v = s.get("key" + i);
  if (v === undefined) missing++;
  else ssum += v;
}
print("strings", s.size, missing, ssum);

// A walk that deletes most of what is behind it and some of what is ahead, so the table is
// compacted under it several times.
const w = new Map();
for (let i = 0; i < N; i++) w.set(i, i);
let visited = 0;
let vsum = 0;
w.forEach((v, k) => {
  visited++;
  if (typeof k === "number") vsum += k;
  w.delete(k);
  if (k % 7 === 0) w.delete(k + 3);
  if (k % 1000 === 0) w.set("added" + k, k);
});
print("walk", visited, vsum, w.size, [...w.keys()].join());

// The same with an iterator, and a second iterator that is left halfway.
const x = new Map();
for (let i = 0; i < N; i++) x.set(i, i);
const late = x.keys();
for (let i = 0; i < 10; i++) late.next();
let xs = 0;
for (const [k] of x) {
  xs += k;
  if (k > 10 && k < N - 10) x.delete(k);
}
print("iterator", xs, x.size, late.next().value, late.next().value, [...late].length);

// Sets: big unions and intersections, and a set emptied and refilled.
const evens = new Set();
const threes = new Set();
for (let i = 0; i < N; i++) {
  if (i % 2 === 0) evens.add(i);
  if (i % 3 === 0) threes.add(i);
}
const both = evens.intersection(threes);
const either = evens.union(threes);
print("sets", evens.size, threes.size, both.size, either.size, evens.difference(threes).size, evens.symmetricDifference(threes).size);
let bsum = 0;
for (const v of both) bsum += v;
print("intersection", bsum, [...both].slice(0, 4).join(), threes.isSubsetOf(either), both.isSupersetOf(new Set([0, 6, 12])));
for (let i = 0; i < N; i++) evens.delete(i);
print("emptied", evens.size, [...evens].length);
for (let i = 0; i < 100; i++) evens.add(i % 10);
print("refilled", evens.size, [...evens].join());
evens.clear();
print("cleared", evens.size);

// An LRU cache: a hit moves its key to the end, a miss past the capacity evicts the first key.
function lru(cap, ops, span) {
  const cache = new Map();
  let hits = 0;
  for (let i = 0; i < ops; i++) {
    const k = (i * 7919 + (i >> 3)) % span;
    if (cache.has(k)) {
      const v = cache.get(k);
      cache.delete(k);
      cache.set(k, v);
      hits++;
    } else {
      cache.set(k, i);
      if (cache.size > cap) cache.delete(cache.keys().next().value);
    }
  }
  return [hits, cache.size, [...cache.keys()].slice(0, 5).join(), [...cache.values()].slice(-3).join()];
}
print("lru", lru(1000, 30000, 1500).join(" "), lru(100, 5000, 120).join(" "));
