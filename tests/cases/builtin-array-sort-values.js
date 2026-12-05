// Array's sort and toSorted on longer arrays of objects and strings: the merge moves the values
// themselves, so every one must come out once (no value lost, none twice, the counts balanced on
// the stats executors), stable, whatever the comparator does; one that throws in the middle of a
// merge leaves the array as it was.
const check = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
let seed = 99;
const next = () => (seed = (Math.imul(seed, 1103515245) + 12345) >>> 0);
const items = [];
for (let i = 0; i < 2000; i++) items.push({ key: next() % 97, id: i, tag: "t" + (next() % 1000) });
const byKey = items.toSorted((a, b) => a.key - b.key);
let stable = true;
for (let i = 1; i < byKey.length; i++) {
  const p = byKey[i - 1], q = byKey[i];
  if (p.key > q.key || (p.key === q.key && p.id > q.id)) stable = false;
}
print(stable, byKey.length, new Set(byKey).size, byKey[0].key, byKey[1999].key, items[0].id);
// The default order: by the values' strings; objects with a toString of their own.
const tags = items.map((o) => o.tag);
const sortedTags = tags.toSorted();
print(sortedTags.slice(0, 4).join(), sortedTags.slice(-3).join(), sortedTags.every((s, i) => i === 0 || sortedTags[i - 1] <= s));
const named = items.slice(0, 300).map((o) => ({ id: o.id, toString: () => o.tag + "/" + o.id }));
named.sort();
print(named.slice(0, 3).map(String).join(), named.length, new Set(named).size);
// In place: the same objects, each once; holes and undefined go last.
const holey = items.slice(0, 500);
holey.length = 520;
holey[505] = undefined;
holey.sort((a, b) => b.id - a.id);
print(holey.length, holey[0].id, holey[499].id, holey[500], 500 in holey, 501 in holey, new Set(holey.slice(0, 500)).size);
// A comparator that throws after many calls (inside a merge): the array is as it was.
const copy = items.slice();
let calls = 0;
print(check(() => copy.sort((a, b) => {
  if (++calls === 5000) throw new Error("enough");
  return a.tag < b.tag ? -1 : a.tag > b.tag ? 1 : 0;
})), copy.every((o, i) => o === items[i]));
print(check(() => tags.toSorted(() => {
  throw new TypeError("at once");
})));
// A comparator that is no order at all: every value still comes out once.
const shuffled = items.toSorted(() => (next() % 3) - 1);
print(shuffled.length, new Set(shuffled).size, shuffled.every((o) => items.includes(o)));
// Strings made as the sort runs, compared and dropped (the seed set again: how often the
// comparator above drew from it is the engine's).
seed = 7;
const made = [];
for (let i = 0; i < 1000; i++) made.push(String.fromCharCode(97 + (next() % 26)) + (next() % 100));
print(made.toSorted((a, b) => a.length - b.length || (a < b ? -1 : a > b ? 1 : 0)).slice(0, 3).join(), made.toSorted().slice(-2).join());
// Numbers: integers and doubles together, both orders.
const nums = [];
for (let i = 0; i < 3000; i++) nums.push(i % 3 ? (next() % 2000) - 1000 : (next() / 2 ** 32 - 0.5) * 1e6);
const asc = nums.toSorted((a, b) => a - b);
print(asc.every((x, i) => i === 0 || asc[i - 1] <= x), nums.toSorted().slice(0, 3).join(), asc.length);
// Inputs with runs of their own: sorted, reversed in groups of equal keys (a run is reversed only
// when strictly descending, so equal keys keep their order), sorted but for a few values, a saw,
// runs up and down; and the same as a typed array's elements. Stable each time.
const keyed = (keys) => keys.map((k, i) => ({ k, i }));
const isStable = (s) => s.every((o, j) => j === 0 || s[j - 1].k < o.k || (s[j - 1].k === o.k && s[j - 1].i < o.i));
const shapes = {
  sorted: Array.from({ length: 1000 }, (_, i) => i >> 2),
  reversed: Array.from({ length: 1000 }, (_, i) => (1000 - i) >> 2),
  nearly: Array.from({ length: 1000 }, (_, i) => (i % 97 === 0 ? 1000 - i : i)),
  saw: Array.from({ length: 1000 }, (_, i) => i % 50),
  updown: Array.from({ length: 1000 }, (_, i) => (Math.floor(i / 100) % 2 ? 100 - (i % 100) : i % 100)),
  short: [3, 2, 1, 1, 2, 3, 0],
};
for (const [name, keys] of Object.entries(shapes)) {
  const s = keyed(keys).toSorted((a, b) => a.k - b.k);
  const t = new Float64Array(keys).sort((a, b) => b - a);
  print(name, isStable(s), s.length, s[0].k, s[s.length - 1].k, t[0], t[t.length - 1], t.every((x, j) => j === 0 || t[j - 1] >= x));
}
