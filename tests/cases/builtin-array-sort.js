// sort and toSorted. The default order compares the elements' strings code unit by code unit;
// undefined goes last and is never passed to the comparator; the sort is stable; a comparator's
// result goes through ToNumber (NaN is 0); a comparator that throws stops the sort and the
// exception propagates. The comparator must be undefined or a function (checked before `this`).
// toSorted sorts a copy and reads missing indices as undefined.
const show = (v) => JSON.stringify(v);
function check(f) {
  try {
    return show(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
// the default order: strings
print(show([3, 1, 10, 2, 21, 100].sort()), show(["b", "a", "C", "B", "", "aa"].sort()), show([true, false, null, "null", 1, "1"].sort()));
print(show([-1, -2, 0, -0, 5].sort()), show([0.5, 1e21, 1e-7, 2].sort()), show(["é", "e", "z", "日", "😀", "￿"].sort()));
print(show([undefined, 3, undefined, 1].sort()), show([undefined].sort()), show([].sort()), show([[2, 1], [1, 2], [1]].sort()));
// comparators
print(show([3, 1, 10, 2].sort((a, b) => a - b)), show([3, 1, 10, 2].sort((a, b) => b - a)), show([1, 2, 3].sort(() => 0)), show([1, 2, 3].sort(() => 0 / 0)));
print(show([3, 1, 2].sort((a, b) => (a < b ? -1 : 1))), show([3, 1, 2].sort((a, b) => "" + (a - b))), show([3, 1, 2].sort((a, b) => (a > b) - (a < b))));
print(show([3, undefined, 1, undefined, 2].sort((a, b) => {
  if (a === undefined || b === undefined) throw new Error("undefined compared");
  return a - b;
})));
// stability: equal keys keep their order
const people = [];
const names = ["e", "a", "d", "b", "c", "f", "g", "h", "i", "j", "k", "l"];
for (let i = 0; i < 40; i++) people.push({ name: names[i % names.length] + i, age: i % 4 });
const byAge = people.slice().sort((x, y) => x.age - y.age);
let stable = true;
for (let i = 1; i < byAge.length; i++) {
  if (byAge[i - 1].age === byAge[i].age && byAge[i - 1].name > byAge[i].name && byAge[i - 1].name.length === byAge[i].name.length) stable = false;
}
print(stable, byAge[0].name, byAge[1].name, byAge[10].name, byAge[39].name);
const tags = ["b1", "a1", "b2", "a2", "b3", "a3", "c1", "a4"];
print(show(tags.slice().sort((x, y) => x.charCodeAt(0) - y.charCodeAt(0))));
// larger inputs, already sorted and reversed
const nums = [];
for (let i = 0; i < 300; i++) nums.push((i * 7919) % 1000);
const sorted = nums.slice().sort((a, b) => a - b);
let ok = true;
for (let i = 1; i < sorted.length; i++) if (sorted[i - 1] > sorted[i]) ok = false;
print(ok, sorted[0], sorted[299], sorted.length, show(nums.slice(0, 5)));
const rev = [];
for (let i = 50; i > 0; i--) rev.push(i);
print(show(rev.sort((a, b) => a - b).slice(0, 5)), show(rev.sort().slice(0, 5)));
// sort is in place and returns this; toSorted copies
const a = [3, 1, 2];
print(a.sort() === a, show(a));
const b = [3, 1, 2];
const bs = b.toSorted();
print(show(bs), show(b), bs === b, show(b.toSorted((x, y) => y - x)), show([].toSorted()), show([undefined, 1].toSorted()));
// a comparator that throws stops the sort; one that mutates the array is followed
let calls = 0;
print(check(() => [5, 4, 3, 2, 1].sort(() => {
  calls++;
  if (calls === 3) throw new TypeError("third call");
  return 1;
})), calls);
const mut = [3, 2, 1];
print(show(mut.sort((x, y) => {
  mut[0] = 99;
  return x - y;
})), show(mut));
// an inconsistent comparator still ends with the same elements
const random = [];
for (let i = 0; i < 50; i++) random.push(i);
let flip = 0;
random.sort(() => {
  flip++;
  return flip % 3 === 0 ? -1 : 1;
});
let sum = 0;
for (let i = 0; i < random.length; i++) sum += random[i];
print(random.length, sum);
// array-likes: sort keeps them array-likes; toSorted reads missing indices as undefined
const like = { length: 3, 0: "c", 1: "a", 2: "b", sort: [].sort, toSorted: [].toSorted };
like.sort();
print(like[0], like[1], like[2], like.length);
print(show({ length: 3, 0: "z", 2: "y", toSorted: [].toSorted }.toSorted()), show({ length: 2, toSorted: [].toSorted }.toSorted()));
// the comparator check comes first
print(check(() => [1].sort(5)), check(() => [1].sort(null)), check(() => [1].sort("abc")), check(() => [1].sort({})));
print(check(() => [1].sort([1, 2])), check(() => [1].sort(true)), check(() => [1].toSorted(-0)), check(() => [1].toSorted(new Error("x"))));
const sort = [].sort;
const toSorted = [].toSorted;
print(check(() => sort()), check(() => toSorted()), check(() => sort(5)), check(() => toSorted(5)));
print([].sort.length, [].toSorted.length);
