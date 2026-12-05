// Dense arrays (docs/language.md, "Dense arrays"): an array stored into a place declared `f64[]` /
// `i32[]` becomes dense, and is an ordinary array for everything a program can observe: every
// mutating and non-mutating method of Array.prototype, `length`, iteration, spread, JSON,
// `Array.isArray`, `instanceof`, keys and descriptors. Numbers only here, so node prints the same.
const a: f64[] = [5, 1.5, 4, 2, 3];
const w: i32[] = [7, -2, 9];
print(Array.isArray(a), a instanceof Array, a.length, JSON.stringify(a), JSON.stringify(w));
print([...a].join(","), Object.keys(w).join(","), JSON.stringify(Object.getOwnPropertyDescriptor(a, 1)));
let it = "";
for (const x of a) it += x + ";";
for (const k in w) it += k + "|";
print(it);
// Non-mutating methods.
print(a.map((x) => x * 2).join(","), a.filter((x) => x > 2).join(","), a.slice(1, 3).join(","), a.concat([9], w).join(","));
print(a.indexOf(4), a.lastIndexOf(2), a.includes(1.5), a.join("-"), a.reduce((s, x) => s + x, 0), a.reduceRight((s, x) => s + "" + x, ""));
print(a.find((x) => x > 3), a.findIndex((x) => x > 3), a.findLast((x) => x < 3), a.findLastIndex((x) => x < 3), a.every((x) => x > 0), a.some((x) => x > 4));
print(a.at(-1), a.toSorted((x, y) => x - y).join(","), a.toReversed().join(","), a.with(0, 6).join(","), a.toSpliced(1, 2, 8).join(","));
print([...a.entries()].join(";"), [...a.keys()].join(","), [...a.values()].join(","), [a, w].flat().join(","), a.flatMap((x) => [x, -x]).length);
print(a.toString(), String(w), a.join(), JSON.stringify(a));
// Mutating methods: each keeps the array an array of numbers.
a.push(6, 7);
print(a.join(","), a.length);
print(a.pop(), a.shift(), a.join(","));
print(a.unshift(10, 11), a.join(","));
print(a.splice(2, 3, 20, 21, 22, 23).join(","), a.join(","));
print(a.splice(1, 4).join(","), a.join(","));
a.sort((x, y) => x - y);
print(a.join(","));
a.reverse();
print(a.join(","));
a.fill(0.5, 1, 3);
print(a.join(","));
a.copyWithin(0, 2);
print(a.join(","));
a.length = 2;
print(a.join(","), a.length);
a[a.length] = 99;
a[0] = 1.25;
print(a.join(","), a.length);
w.sort();
w.splice(1, 1);
print(w.join(","), w.length);
// Through the generic paths: `call` on a dense array, Reflect, Object.assign.
Array.prototype.push.call(a, 3);
Reflect.set(a, 1, 4);
Object.assign(a, [8]);
print(a.join(","), Reflect.get(a, 2), Object.entries(a).join(";"));
// Elements read and written by typed code, and the same array as a value.
function total(v: f64[]): f64 {
  let s: f64 = 0;
  const n: i32 = i32(v.length);
  for (let i: i32 = 0; i < n; i++) s = s + f64(v[i] * 1);
  return s;
}
function twice(v: f64[]): void {
  const n: i32 = i32(v.length);
  for (let i: i32 = 0; i < n; i++) v[i] = v[i] * 2;
}
twice(a);
print(total(a), a.join(","), total(a.slice(1)), total(a.map((x) => x + 1)));
const made: f64[] = a.concat([1, 2]);
twice(made);
print(made.join(","), a.join(","));
