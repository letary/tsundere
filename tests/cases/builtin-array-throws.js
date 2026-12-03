// A callback that throws in the middle of every builtin that calls one: the exception reaches the
// caller's handler, the work stops there, and (on the stats executors) every count balances,
// including the values the builtin held when it stopped.
// `boom(at, result)` throws on its at-th call and returns `result` before (the value when none).
function boom(at, result) {
  let n = 0;
  return function (a, b) {
    n++;
    if (n === at) throw new Error("boom " + n);
    return result === undefined ? a : result;
  };
}
function check(name, f) {
  try {
    f();
    print(name, "returned");
  } catch (e) {
    print(name, e.message);
  }
}
function data() {
  return [{ k: 1 }, [2], "three", { k: 4 }, [5, [6]]];
}
check("forEach", () => data().forEach(boom(2)));
check("map", () => data().map(boom(3)));
check("filter", () => data().filter(boom(4)));
check("find", () => data().find(boom(2, false)));
check("findIndex", () => data().findIndex(boom(3, false)));
check("findLast", () => data().findLast(boom(2, false)));
check("findLastIndex", () => data().findLastIndex(boom(4, false)));
check("some", () => data().some(boom(2, false)));
check("every", () => data().every(boom(3, true)));
check("reduce", () => data().reduce(boom(2), {}));
check("reduceRight", () => data().reduceRight(boom(2)));
check("flatMap", () => data().flatMap(boom(4)));
check("sort", () => data().sort(boom(3, 1)));
check("toSorted", () => data().toSorted(boom(2, -1)));
check("from", () => Array.from(data(), boom(3)));
check("stringify toJSON", () => JSON.stringify({ a: { k: [1] }, b: { toJSON: boom(1) } }));
check("stringify replacer", () => JSON.stringify(data(), function (k, v) {
  if (k === "1") throw new Error("replacer at " + k);
  return v;
}));
check("parse reviver", () => JSON.parse('{"a": [1, {"b": "c"}], "d": [2]}', boom(4)));
// the array that was being sorted keeps its elements
const s = [3, 1, 2, { k: 0 }];
check("sort in place", () => s.sort(boom(2, 1)));
print(s.length, typeof s[0], typeof s[3]);
// a throw from a nested builtin unwinds through the outer one
check("nested", () => data().map((v) => [v, v].map(boom(2))));
check("deep", () => [[1, [2]], [3]].map((x) => x.flatMap((y) => [y].filter(boom(1)))));
check("stringify inside join", () => [1, [2]].join(JSON.stringify([{ toJSON: boom(1) }])));
check("keys then values", () => Object.values({ a: [1], b: [2] }).map(boom(2)));
check("fromEntries", () => Object.fromEntries(data().map(boom(2))));
