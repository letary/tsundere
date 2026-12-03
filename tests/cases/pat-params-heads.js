// Patterns in parameters, catch clauses and loop heads: object and array parameters with and
// without defaults, a default for the whole pattern, rest as a pattern, arrows, closures over
// pattern parameters, `catch ({ message })`, for..of heads that destructure (a binding per
// iteration), assignment patterns as loop heads, and a var pattern.
function point({ x, y = 0 }) {
  return x + "," + y;
}
print(point({ x: 1 }), point({ x: 1, y: 2 }));
function pair([a, b] = [1, 2], { c } = { c: 3 }) {
  return a + b + c;
}
print(pair(), pair([10, 20]), pair(undefined, { c: 100 }), pair.length);
function tail(first, ...[second, third]) {
  return first + "/" + second + "/" + third;
}
print(tail(1, 2, 3, 4), tail(1));
const arrow = ({ name }, [n] = [0]) => name + n;
print(arrow({ name: "a" }), arrow({ name: "b" }, [5]));
const makers = [];
function capture({ v }, [w]) {
  makers.push(() => v + w);
}
capture({ v: 1 }, [2]);
capture({ v: 10 }, [20]);
print(makers.map((f) => f()).join());
try {
  point(undefined);
} catch (e) {
  print(e instanceof TypeError);
}
try {
  throw new RangeError("bad range");
} catch ({ name, message }) {
  print(name, message);
}
try {
  throw [1, 2];
} catch ([one, two = "two"]) {
  print(one, two);
}
const fs = [];
for (const [k, v] of [["a", 1], ["b", 2]]) fs.push(() => k + v);
print(fs.map((f) => f()).join());
let sum = "";
for (const { id, tags: [firstTag = "none"] = [] } of [{ id: 1, tags: ["t"] }, { id: 2 }]) sum += id + firstTag + " ";
print(sum.slice(0, sum.length - 1));
let ka, kb;
for ([ka, kb] of [[1, 2], [3, 4]]) {
}
print(ka, kb);
const box = {};
for ({ v: box.last } of [{ v: "x" }, { v: "y" }]) {
}
print(box.last);
for (const [i, ch] of [[0, "a"]]) print(i, ch);
function varPattern() {
  var { vx, vy } = { vx: 1, vy: 2 };
  var [vz] = [3];
  return vx + vy + vz;
}
print(varPattern());
