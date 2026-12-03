// A reviver that returns undefined for an element leaves a hole in its array.
const a = JSON.parse("[1, 2, 3]", (k, v) => (v === 2 ? undefined : v));
print(a.length, JSON.stringify(a), 1 in a);
