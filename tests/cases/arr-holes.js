// Arrays with holes: how they are made, what a hole reads as, what skips it, how it is filled.
const a = new Array(4);
print(a.length, a[0], 0 in a, Object.keys(a).length, JSON.stringify(a), String(a), a.join("-"));
a[2] = "x";
print(2 in a, 1 in a, Object.keys(a).join(), a.indexOf(undefined), a.includes(undefined), a.findIndex((v) => v === undefined));
let visited = "";
a.forEach((v, i) => (visited += i + ":" + v + " "));
for (const k in a) visited += "in" + k + " ";
for (const v of a) visited += "of:" + v + " ";
print(visited, [...a].length, a.some((v) => v === undefined), a.every((v) => v === "x"), a.reduce((s, v) => s + v, ""));

// A write past the end, a longer length, a delete; filling the holes again.
const b = [1, 2, 3];
b[6] = 7;
print(b.length, b[4], Object.keys(b).join(), JSON.stringify(b));
b.length = 9;
delete b[0];
print(b.length, 0 in b, b[0], Object.keys(b).join(), delete b[100], delete b[0], b.hasOwnProperty(0), b.hasOwnProperty(1));
for (let i = 0; i < b.length; i++) b[i] = i;
print(Object.keys(b).length, b.join(""), 8 in b);
try {
  delete b.length;
} catch (e) {
  print(e instanceof TypeError);
}

// Literals, shrinking through holes, pop / push, concat and slice over holes.
const lit = [1, , 3, , ];
print(lit.length, 1 in lit, 3 in lit, lit[1], Object.keys(lit).join());
lit.length = 2;
lit.push(9);
print(lit.length, Object.keys(lit).join(), lit.pop(), lit.pop(), lit.pop(), lit.pop(), lit.length);
const sparse = [, "a", , "b"];
print(sparse.map((v) => v + "!").join(), sparse.filter(() => true).length, sparse.slice(1).length, sparse.concat([1]).length, sparse.reverse().join("|"));
print(Object.entries([, 5]).join(), Object.values([, 5, , 6]).join(), Object.assign({}, [, 1]).hasOwnProperty(0));
const [x, y = "dflt", z] = [, , 3];
const copy = { ...[, "one"] };
print(x, y, z, JSON.stringify(copy), Math.max(...[1, , 3].map((v) => v ?? 0)));
function args() {
  return arguments.length + ":" + arguments[1];
}
print(args(...[1, , 3]), Array.from([, 1]).length, Array.from([, 1])[0], new Array(2).fill(0).join());

// A preallocated array filled in a loop is an ordinary array again.
const pre = new Array(1000);
for (let i = 0; i < pre.length; i++) pre[i] = i * 2;
let sum = 0;
for (let i = 0; i < pre.length; i++) sum += pre[i];
print(sum, Object.keys(pre).length, pre.indexOf(1998));
const one = new Array(3, 4);
const none = new Array(0);
print(one.join(), none.length, Array(2).length, new Array("3").length);
for (const bad of [() => new Array(-1), () => new Array(1.5), () => ([].length = -1)]) {
  try {
    bad();
  } catch (e) {
    print(e instanceof RangeError);
  }
}
