// Named properties of an array: set, read, overwrite, delete, `in`, `hasOwnProperty`, the order
// of the keys (the indices first, then the names as they were added), `length` and the elements
// untouched, JSON (which lists only the elements), spread, `for..in`, and sites that meet arrays
// with and without names (their shapes differ).
const a = [1, 2, 3];
a.index = 7;
a["input"] = "abc";
print(a.index, a.input, a.length, a[0], a.join("-"));
print(Object.keys(a).join(","), JSON.stringify(a), "index" in a, "input" in a, "groups" in a);
print(a.hasOwnProperty("index"), a.hasOwnProperty("length"), a.hasOwnProperty("2"), Array.isArray(a));
const keys = [];
for (const k in a) keys.push(k);
print(keys.join(","));
print(JSON.stringify({ ...a }), [...a].join(","));
a.index = 8;
a.push(4);
print(a.index, a.length, Object.keys(a).join(","));
delete a.index;
print(a.index, "index" in a, Object.keys(a).join(","), a.length);
a.index = 9;
print(Object.keys(a).join(","));

// a name that is an index or `length` stays what it is
const b = [];
b["0"] = "zero";
b.length = 1;
b.name = "b";
print(b.length, b[0], b.name, Object.keys(b).join(","));
b.length = 0;
print(b.length, b.name, Object.keys(b).join(","));

// many names: past the dictionary limit
const c = [0];
for (let i = 0; i < 80; i++) c["k" + i] = i;
let sum = 0;
for (let i = 0; i < 80; i++) sum += c["k" + i];
print(sum, Object.keys(c).length, c.length);
for (let i = 0; i < 80; i += 2) delete c["k" + i];
print(Object.keys(c).length, c.k1, c.k2, c.k79);

// one site, arrays with and without names, and an object with the same names
function read(x) {
  return x.index;
}
function write(x, v) {
  x.index = v;
}
const plain = [5];
const named = [6];
named.index = 60;
const obj = { index: 70 };
let out = [];
for (let i = 0; i < 4; i++) {
  out.push(read(plain), read(named), read(obj));
  write(named, 61 + i);
  write(obj, 71 + i);
}
for (let i = 0; i < 3; i++) {
  const arr = [i];
  write(arr, i * 10);
  out.push(read(arr), arr.length, arr[0]);
}
print(out.join(","));

// methods still found through Array.prototype; a name shadows one
const d = [3, 1, 2];
d.extra = { deep: [1, 2] };
print(d.slice().sort().join(""), d.map((x) => x * 2).join(","), d.extra.deep.length, d.indexOf(1));
d.join = () => "own join";
print(d.join(), [9, 8].join(), d.length);
// held values are released with the array (the stats executors check the counts)
function make(n) {
  const r = [];
  for (let i = 0; i < n; i++) {
    const m = ["x" + i];
    m.index = i;
    m.input = "s" + i;
    m.groups = { g: [i] };
    r.push(m);
  }
  return r;
}
const ms = make(50);
print(ms.length, ms[49].index, ms[49].input, ms[49].groups.g[0], ms[10][0]);
