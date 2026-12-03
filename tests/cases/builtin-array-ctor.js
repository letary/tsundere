// The Array constructor and its statics. Array(...) and new Array(...) are the same; one number
// argument is a length (only 0 is representable: no holes; new Array(n) is
// builtin-array-ctor-holes.js), anything else makes the elements. Array.of always makes elements.
// Array.from reads an array and a string as their iterators do (a string by code point, an
// array's length again at each step), anything else as an array-like; mapfn gets (value, index)
// and thisArg.
const show = (v) => JSON.stringify(v);
function check(f) {
  try {
    return show(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
print(show(Array()), show(new Array()), show(Array(0)), show(new Array(-0)), Array(0).length);
print(show(Array(1, 2)), show(new Array("3")), show(Array(true)), show(Array(null)), show(Array("a", "b", "c")));
print(show(Array([1])), Array([1, 2]).length, Array([1, 2])[0].length, show(new Array(undefined)), new Array(undefined).length);
print(check(() => Array(-1)), check(() => new Array(1.5)), check(() => Array(4294967296)), check(() => new Array(0 / 0)));
print(check(() => Array(1 / 0)), check(() => Array(-0.5)));
print(Array.length, Array.name, typeof Array, typeof Array.prototype, Array.prototype === Array.prototype);
print(Array.isArray.length, Array.of.length, Array.from.length, Array.isArray.name, Array.from.name, Array.of.name);
// a new array inherits from Array.prototype
const made = new Array(1, 2, 3);
print(made.join("-"), made.push(4), made.length, made.map === [].map, made instanceof Array, [] instanceof Array, {} instanceof Array);
print(Array.prototype.push === made.push, Array.prototype.indexOf === [].indexOf, typeof Array.prototype.flatMap);
// isArray
print(Array.isArray([]), Array.isArray([[]]), Array.isArray({ length: 0 }), Array.isArray("abc"), Array.isArray(), Array.isArray(null));
print(Array.isArray(Array.of()), Array.isArray(Array.from("x")), Array.isArray(new Array()), Array.isArray(Math));
// of
print(show(Array.of()), show(Array.of(7)), show(Array.of(1, 2, 3)), show(Array.of(undefined)), Array.of(undefined).length, show(Array.of(-1.5)));
// from: arrays, strings, array-likes, other values
print(show(Array.from([1, 2, 3])), show(Array.from([])), Array.from([1]) === [1], show(Array.from("abc")), show(Array.from("")));
print(show(Array.from("a😀b")), Array.from("a😀b").length, Array.from("😀")[0].length, show(Array.from("\ud800x")), Array.from("x\ud800")[1].length);
print(show(Array.from({ length: 3, 0: "a", 2: "c" })), show(Array.from({ length: "2" })), show(Array.from({})), show(Array.from({ length: -1 })));
print(show(Array.from(5)), show(Array.from(true)), show(Array.from({ 0: "x" })), show(Array.from({ length: 1.7, 0: "y" })));
print(show(Array.from(function (a, b) {})), show(Array.from(Math.max)));
const src = [1, 2];
const copy = Array.from(src);
copy.push(3);
print(show(src), show(copy), copy === src);
// mapfn and thisArg
print(show(Array.from([1, 2, 3], (v, i) => v * 10 + i)), show(Array.from("ab", (c, i) => c + i)));
print(show(Array.from({ length: 3 }, (v, i) => i * i)), show(Array.from([1, 2], function (v) {
  return v * this.m;
}, { m: 5 })));
print(show(Array.from([4], function () {
  return this === undefined;
})));
const seen = [];
Array.from([7, 8], function (v, i) {
  seen.push(arguments_length(v, i));
  return v;
});
function arguments_length(a, b) {
  return a + ":" + b;
}
print(show(seen));
// an array's length is read at each step: elements pushed during the mapping are visited
const growing = [1, 2];
let steps = 0;
print(show(Array.from(growing, (v) => {
  steps++;
  if (growing.length < 5) growing.push(v * 10);
  return v;
})), steps, show(growing));
// an array-like's length is read once
const like = { length: 2, 0: "a", 1: "b" };
print(show(Array.from(like, (v) => {
  like.length = 5;
  return v;
})));
// errors: mapfn is checked first, then the items
print(check(() => Array.from([1], 5)), check(() => Array.from([1], {})), check(() => Array.from([1], null)));
print(check(() => Array.from(null)), check(() => Array.from(undefined)), check(() => Array.from()), check(() => Array.from(null, 5)));
print(check(() => Array.from({ length: 4294967296 })));
// a mapfn that throws stops the copy
let mapped = 0;
print(check(() => Array.from([1, 2, 3], (v) => {
  mapped++;
  if (v === 2) throw new RangeError("stop at " + v);
  return v;
})), mapped);
