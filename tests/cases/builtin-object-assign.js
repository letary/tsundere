// Object.assign and Object.fromEntries. assign copies each source's own enumerable properties onto
// the target with Set (an array target takes elements), skips undefined and null sources, reads a
// string source's indices, and returns the target. fromEntries makes an object from [key, value]
// entries: keys through ToPropertyKey, a later entry replacing an earlier one; the iterables there
// are arrays and strings.
const show = (v) => JSON.stringify(v);
function check(f) {
  try {
    return show(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
const target = { a: 1 };
const r = Object.assign(target, { b: 2 }, null, undefined, { a: 3, c: { d: 4 } }, "xy", 5, true);
print(r === target, show(target), Object.keys(target).length);
const src = { inner: [1] };
const copy = Object.assign({}, src);
print(copy.inner === src.inner, show(copy), show(Object.assign({})), show(Object.assign({}, [7, 8])));
print(show(Object.assign([1, 2, 3], { 1: "b" })), show(Object.assign([1, 2], [9])), show(Object.assign([], "ab")));
print(show(Object.assign({ z: 0 }, { 2: "x", a: 1, 1: "y" })), show(Object.assign({}, new Error("hidden"), Math)));
// the target is not converted when it is an object; undefined and null are TypeErrors
print(check(() => Object.assign(null)), check(() => Object.assign(undefined, {})), check(() => Object.assign()));
// a source's properties are read in order, and later sources win
const order = Object.assign({}, { x: 1, y: 2 }, { y: 3, z: 4 }, { x: 5 });
print(show(order), show(Object.keys(order)));
// fromEntries
print(show(Object.fromEntries([["a", 1], ["b", [2]], ["a", 3]])), show(Object.fromEntries([])), show(Object.fromEntries("")));
print(show(Object.fromEntries([[1, "one"], [true, "t"], [null, "n"], [undefined, "u"], [1.5, "f"], [-0, "z"]])));
print(show(Object.fromEntries([["x"], [], [[1], 2], ["k", 1, 2]])), show(Object.fromEntries([{ 0: "p", 1: "q" }, "ab".length === 2 ? ["s", 1] : []])));
const back = Object.fromEntries(Object.entries({ p: 1, q: [2], r: { s: 3 } }));
print(show(back), show(Object.keys(back)));
const doubled = Object.fromEntries(Object.entries({ a: 1, b: 2 }).map((e) => [e[0] + e[0], e[1] * 2]));
print(show(doubled));
// the entries array is read with its length at each step
const growing = [["a", 1]];
const grown = Object.fromEntries(growing.map((e) => e));
print(show(grown));
// errors: not iterable, not an entry
print(check(() => Object.fromEntries()), check(() => Object.fromEntries(null)), check(() => Object.fromEntries({})), check(() => Object.fromEntries(5)));
print(check(() => Object.fromEntries(true)), check(() => Object.fromEntries(() => 1)), check(() => Object.fromEntries("ab")), check(() => Object.fromEntries("😀")));
print(check(() => Object.fromEntries([1])), check(() => Object.fromEntries([null])), check(() => Object.fromEntries([["ok", 1], "ab"])), check(() => Object.fromEntries([undefined])));
print(Object.assign.length, Object.fromEntries.length, Object.assign.name, Object.fromEntries.name);
