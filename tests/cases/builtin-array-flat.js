// concat, flat, flatMap. concat spreads arrays (IsConcatSpreadable is IsArray here: no symbols) and
// adds anything else as one element, `this` first. flat flattens arrays `depth` levels deep
// (default 1, negative 0, Infinity all the way) skipping missing indices; flatMap maps, then
// flattens one level. A cycle under an infinite depth is the stack-overflow RangeError.
const show = (v) => JSON.stringify(v);
function check(f) {
  try {
    return show(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
const inf = 1 / 0;
// concat
const a = [1, 2];
const c = a.concat(3, [4, 5], [[6]], "x", { length: 1, 0: "y" }, null, undefined);
print(show(c), c.length, show(a), a.concat() === a, show(a.concat()), show([].concat()), show([].concat([], [])));
const inner = [9];
const nested = [1].concat([inner]);
print(nested[1] === inner, show([1].concat(inner)), show(["a"].concat("bc")), show([1].concat(true, 0 / 0, -0)));
const like = { length: 2, 0: "p", 1: "q", concat: [].concat, flat: [].flat, flatMap: [].flatMap };
const lc = like.concat([1]);
print(lc.length, lc[0] === like, lc[1]);
const self = [1, 2];
print(show(self.concat(self, self)));
// flat
const deep = [1, [2, [3, [4, [5]]]]];
print(show(deep.flat()), show(deep.flat(2)), show(deep.flat(inf)), show(deep.flat(0)), show(deep.flat(-1)), show(deep.flat("2")));
print(show(deep.flat(0 / 0)), show(deep.flat(1.9)), show(deep.flat(null)), show(deep.flat(undefined)), show([[]].flat()), show([[], [[]]].flat(inf)));
print(show([1, [2, 3], [[4]], "ab", [{ k: 1 }]].flat()), show([].flat()), deep.flat(inf).length);
const shared = [7];
const flatShared = [shared, shared].flat(0);
print(flatShared[0] === shared, show([shared, shared].flat()));
print(show(like.flat()), show({ length: 3, 0: [1, 2], 2: [3], flat: [].flat }.flat()));
// a deep nesting flattens; a cycle under Infinity overflows the stack
let tower = [0];
for (let i = 1; i < 50; i++) tower = [tower, i];
print(tower.flat(inf).length, tower.flat(inf)[49], tower.flat(3).length);
const cyc = [1];
cyc.push(cyc);
print(check(() => cyc.flat(inf)), show(cyc.flat(1).length), cyc.flat(2).length);
cyc.pop();
// flatMap
print(show([1, 2, 3].flatMap((v) => [v, v * 10])), show([1, 2].flatMap((v) => [[v]])), show([1, 2].flatMap((v) => v)), show(["a b", "c"].flatMap((s) => [s.slice(0, 1)])));
print(show([1, 2, 3].flatMap((v, i, arr) => (arr.length === 3 ? [i] : []))), show([].flatMap((v) => [v])), show([1].flatMap(() => [])));
print(show([1, 2].flatMap(function (v) {
  return [v * this.k];
}, { k: 3 })), show(like.flatMap((v) => [v, v])));
// errors
print(check(() => [1].flatMap(5)), check(() => [].flatMap()), check(() => [1].flatMap({})));
const fns = [[].concat, [].flat, [].flatMap];
for (let i = 0; i < fns.length; i++) {
  const f = fns[i];
  print(check(() => f((v) => v)));
}
print([].concat.length, [].flat.length, [].flatMap.length);
