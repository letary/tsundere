// find, findIndex, findLast, findLastIndex, some, every. The find family visits every index below
// the length read first, a missing one as undefined, and passes (element, index, array) and
// thisArg; some and every skip missing indices and stop at the first element that decides.
// A predicate that is not callable is a TypeError before anything runs, even on an empty array.
const show = (v) => JSON.stringify(v);
function check(f) {
  try {
    return show(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
const a = [5, 12, 8, 130, 44];
print(a.find((v) => v > 10), a.findIndex((v) => v > 10), a.findLast((v) => v > 10), a.findLastIndex((v) => v > 10));
print(a.find((v) => v > 1000), a.findIndex((v) => v > 1000), a.findLast((v) => v < 0), a.findLastIndex((v) => v < 0));
print([].find(() => true), [].findIndex(() => true), [].findLast(() => true), [].findLastIndex(() => true));
print([0 / 0].findIndex((v) => v !== v), [undefined].find(() => true), [undefined].findIndex((v) => v === undefined));
print(show([1, 2, 3].find((v, i, arr) => arr === a)), [1, 2, 3].findLast((v, i, arr) => i === 0 && arr.length === 3));
print([1, 2, 3].find(function (v) {
  return v === this.want;
}, { want: 2 }), [1, 2, 3].findLastIndex(function (v) {
  return v === this.want;
}, { want: 2 }));
const objs = [{ id: 1 }, { id: 2 }, { id: 2 }];
print(objs.find((o) => o.id === 2) === objs[1], objs.findLast((o) => o.id === 2) === objs[2], objs.findIndex((o) => o.id === 3));
// the order of visits, and the truthiness of the result
const order = [];
[10, 20, 30].findLast((v, i) => {
  order.push(i);
  return false;
});
[10, 20, 30].find((v, i) => {
  order.push(i);
  return "";
});
print(show(order), [1, 2].find(() => "yes"), [1, 2].findIndex(() => 0), [1, 2].findLastIndex(() => ({})));
// the length is read once; elements changed ahead are seen with their new value
const grow = [1, 2, 3];
let visits = 0;
print(grow.find((v) => {
  visits++;
  grow.push(v);
  return false;
}), visits, grow.length);
const shrink = [1, 2, 3, 4];
const got = [];
shrink.find((v, i) => {
  got.push(v);
  if (i === 0) shrink.pop();
  return false;
});
print(show(got));
const ahead = [1, 2, 3];
print(ahead.findIndex((v, i, arr) => {
  if (i === 0) arr[2] = 99;
  return v === 99;
}));
// array-likes, missing indices read as undefined
const like = { length: 3, 0: "a", 2: "c", find: [].find, findIndex: [].findIndex, findLast: [].findLast, findLastIndex: [].findLastIndex };
const visited = [];
print(like.find((v, i) => {
  visited.push(i + ":" + v);
  return false;
}), show(visited), like.findIndex((v) => v === undefined), like.findLast((v) => v !== undefined), like.findLastIndex((v) => v === "a"));
// some and every
print([1, 2, 3].some((v) => v > 2), [1, 2, 3].some((v) => v > 3), [].some(() => true), [1, 2, 3].every((v) => v > 0), [1, 2, 3].every((v) => v > 1), [].every(() => false));
print([0, "", null].some((v) => v), [1, "x", {}].every((v) => v), [0 / 0].some((v) => v !== v));
const someOrder = [];
[1, 2, 3, 4].some((v, i) => {
  someOrder.push(i);
  return v === 2;
});
[1, 2, 3, 4].every((v, i) => {
  someOrder.push(i);
  return v < 3;
});
print(show(someOrder));
const sparse = { length: 4, 1: "b", 3: "d", some: [].some, every: [].every };
const sv = [];
print(sparse.some((v, i) => {
  sv.push(i);
  return false;
}), sparse.every((v) => v !== undefined), show(sv));
print([1, 2].some(function (v) {
  return this.n === v;
}, { n: 2 }), [1, 2].every(function () {
  return this === undefined;
}));
// not callable, and `this` undefined: each names itself
print(check(() => [1].find(5)), check(() => [1].findIndex("x")), check(() => [1].findLast({})), check(() => [].findLastIndex(null)));
print(check(() => [1].some(5)), check(() => [].every(undefined)), check(() => [].some(true)));
const fns = [[].find, [].findIndex, [].findLast, [].findLastIndex, [].some, [].every];
for (let i = 0; i < fns.length; i++) {
  const f = fns[i];
  print(check(() => f(() => true)));
}
print([].find.length, [].findIndex.length, [].findLast.length, [].findLastIndex.length, [].some.length, [].every.length);
print([].find.name, [].findLastIndex.name, [].some.name, [].every.name);
