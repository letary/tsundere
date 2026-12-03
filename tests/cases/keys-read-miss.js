// A read of a key that no object has does not intern the name; a later write does, and every
// way of naming the key then finds it: the same string value, another string with the same
// units, a number, a literal.
const o = {};
let misses = 0;
for (let i = 0; i < 1000; i = i + 1) {
  if (o[i] === undefined && o["k" + i] === undefined) misses = misses + 1;
}
print(misses);
const key = "fresh" + 1;
print(o[key]);
o[key] = "set";
print(o[key], o["fresh1"], o["fre" + "sh1"]);
o[123456] = "n";
print(o["123456"], o[123456], o[123456.0]);
// strings and arrays read missing names the same way
const s = "abc";
print(s["zz" + 1], [1, 2]["missing" + 2], s["len" + "gth"], [1, 2]["len" + "gth"]);
// an array-like with indices missing: only the present ones are visited
const like = { length: 6, forEach: [].forEach, 1: "a", 4: "b" };
like.forEach(function (v, k) {
  print(k, v);
});
print([3, 4].indexOf(4));
