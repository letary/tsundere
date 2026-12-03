// reduce and reduceRight: callbackfn(accumulator, element, index, array) over the elements present,
// from the initial value when one is passed (even undefined), else from the first element present;
// no initial value and nothing present is a TypeError. The callback is called with `this`
// undefined; the length is read once.
const show = (v) => JSON.stringify(v);
function check(f) {
  try {
    return show(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
const a = [1, 2, 3, 4];
print(a.reduce((acc, v) => acc + v), a.reduce((acc, v) => acc + v, 10), a.reduceRight((acc, v) => acc + v), a.reduceRight((acc, v) => acc + "" + v, ""));
print(a.reduce((acc, v) => acc * v, 1), [5].reduce((acc, v) => acc + v), [5].reduce((acc, v) => acc + v, 1), [].reduce((acc, v) => acc + v, "init"));
print(a.reduce((acc, v) => acc, undefined), [].reduceRight((acc) => acc, null), show([[1, 2], [3]].reduce((acc, v) => acc.concat(v), [])));
const calls = [];
a.reduce((acc, v, i, arr) => {
  calls.push(acc + "/" + v + "/" + i + "/" + (arr === a));
  return acc + v;
});
a.reduceRight((acc, v, i) => {
  calls.push(acc + "\\" + v + "\\" + i);
  return acc + v;
}, 0);
print(show(calls));
print([1, 2].reduce(function () {
  return this === undefined;
}, 0));
// objects as accumulators: a count by key
const words = ["a", "b", "a", "c", "b", "a"];
const counts = words.reduce((acc, w) => {
  acc[w] = (acc[w] === undefined ? 0 : acc[w]) + 1;
  return acc;
}, {});
print(show(counts));
// no initial value: the first element present starts it; none at all is a TypeError
print(check(() => [].reduce((x) => x)), check(() => [].reduceRight((x) => x)));
const holes = { length: 3, reduce: [].reduce, reduceRight: [].reduceRight };
print(check(() => holes.reduce((x) => x)), check(() => holes.reduceRight((x) => x)), holes.reduce((x) => x, "kept"));
const sparse = { length: 5, 1: "b", 3: "d", reduce: [].reduce, reduceRight: [].reduceRight };
print(sparse.reduce((acc, v, i) => acc + v + i), sparse.reduceRight((acc, v, i) => acc + v + i), sparse.reduce((acc, v) => acc + v, ">"));
// the length is read once; a missing index is skipped when its turn comes
const grow = [1, 2, 3];
print(grow.reduce((acc, v) => {
  grow.push(v);
  return acc + v;
}), grow.length);
const shrink = [1, 2, 3, 4];
print(shrink.reduce((acc, v) => {
  shrink.pop();
  return acc + v;
}), shrink.length);
const shrinkR = [1, 2, 3, 4];
print(shrinkR.reduceRight((acc, v, i) => {
  shrinkR.pop();
  return acc + "," + v + "@" + i;
}, "r"), shrinkR.length);
// not callable (checked before the empty test), `this` undefined
print(check(() => [].reduce()), check(() => [1].reduce(5)), check(() => [1].reduceRight("f", 0)), check(() => [].reduceRight(null, 1)));
const reduce = [].reduce;
const reduceRight = [].reduceRight;
print(check(() => reduce((x) => x, 0)), check(() => reduceRight((x) => x, 0)));
print([].reduce.length, [].reduceRight.length, [].reduce.name, [].reduceRight.name);
