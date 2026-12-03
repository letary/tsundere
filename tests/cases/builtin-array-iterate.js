// Array.prototype.forEach, map and filter: the callback gets (element, index, array) and the
// thisArg; the length is read once, before the first call; an index that is gone when its turn
// comes is skipped (forEach, filter); a callback that is not callable is a TypeError before
// anything runs, even on an empty array (V8's messages).
const a = [10, 20, 30];
a.forEach(function (v, i, arr) {
  print(v, i, arr === a, arr.length, this === undefined);
});
const ctx = { tag: "ctx" };
a.forEach(function (v) {
  print(this.tag, v);
}, ctx);
print(a.forEach((v) => v * 2), typeof a.forEach, a.forEach === [].forEach);
print([].forEach((v) => print("never")), [].map((v) => v).length, [].filter((v) => true).length);
// map: a new array of the results
const doubled = a.map((v, i) => v * 2 + i);
print(doubled, doubled.length, doubled === a, a);
print(a.map((v, i, arr) => arr === a), a.map(function () {
  return this.tag;
}, ctx));
print([1, 4, 9, 16].map(Math.sqrt), ["a", "b"].map((s, i) => s + i), [-1.5, 2.5].map(Math.floor));
print([1, 2, 3].map((v) => [v, v * v]).length, [1, 2, 3].map((v) => [v, v * v])[2]);
// the index a callback gets is an integer: as an index it reads the element
const squares = [0, 1, 4, 9];
print(squares.map((v, i) => squares[i] === v), squares.map((v, i) => i / 2));
// filter keeps the elements, by ToBoolean of the result
const mixed = [0, 1, "", "x", null, undefined, -0, 0 / 0, [], {}, false, true];
print(mixed.filter((v) => v).length, mixed.filter((v) => !v).length);
const kept = mixed.filter((v, i) => (i % 3 === 0 ? 1 : ""));
print(kept.length, kept);
print([5, 6, 7, 8].filter((v, i) => i > 1), [5, 6].filter(() => 0).length);
const objs = [{ n: 1 }, { n: 2 }, { n: 3 }];
const big = objs.filter((o) => o.n > 1);
print(big.length, big[0] === objs[1], big[1] === objs[2], objs.filter((o) => o) === objs);
// the length is read once: elements pushed during the iteration are not visited
const grow = [1, 2, 3];
let visits = 0;
grow.forEach((v) => {
  visits++;
  grow.push(v * 10);
});
print(visits, grow.length, grow);
const grown = [1, 2].map((v, i, arr) => {
  arr.push(0);
  return v;
});
print(grown, grown.length);
// elements popped during the iteration are not visited
const shrink = [1, 2, 3, 4, 5];
const seen = [];
shrink.forEach((v) => {
  seen.push(v);
  shrink.pop();
});
print(seen, shrink);
const shrink2 = [1, 2, 3, 4];
print(
  shrink2.filter((v, i, arr) => {
    arr.pop();
    return true;
  }),
  shrink2,
);
// an element written ahead is seen with its new value
const rewrite = [1, 2, 3];
rewrite.forEach((v, i, arr) => {
  if (i + 1 < arr.length) arr[i + 1] = arr[i + 1] * 100;
  print(v);
});
// a callback that is not callable
function check(f) {
  try {
    return "ok " + f();
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
print(check(() => [1].forEach(5)));
print(check(() => [1].forEach("abc")));
print(check(() => [1].map({})));
print(check(() => [1].filter([1])));
print(check(() => [].forEach()));
print(check(() => [].map(null)));
print(check(() => [].filter(true)));
print(check(() => [1].map(1.5)));
let called = 0;
print(check(() => [1, 2].map(() => called++, 1) + [1].map(7)), called);
// `this` undefined: the method's own message (forEach, map, filter name themselves)
const forEach = [].forEach;
const map = [].map;
const filter = [].filter;
print(check(() => forEach((v) => v)));
print(check(() => map((v) => v)));
print(check(() => filter(null)));
