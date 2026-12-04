// `slice` of an array without holes copies its elements at once (`Cx::slice_holeless`): what it
// makes is the ordinary array reading them one by one makes, whatever the source is (a dense
// `f64[]` array's copy is no dense array: a string stored into it stays one), with every range,
// heap elements shared, a subclass's species and a holey source left to the generic path; and an
// array made dense whose elements are numbers of the kind already keeps them (`dense::make`).
const a = [1, 2, 3, 4, 5];
const b = a.slice();
b[0] = "x" as any;
print(b.join(), a.join(), b.length, Array.isArray(b), b !== a);
print(a.slice(1, 3).join(), a.slice(-2).join(), a.slice(3, 1).length, a.slice(0, 99).join(), a.slice(2.5).join());
const objs = [{ v: 1 }, { v: 2 }];
const c = objs.slice();
print(c[0] === objs[0], c.length, c[1].v);
const holey = [1, , 3];
const h = holey.slice();
print(1 in h, h.length, h[2]);
class Sub extends Array {}
const s = Sub.from([1, 2, 3]).slice();
print(s instanceof Sub, s.length);
const d: f64[] = [1.5, -0, NaN, 4];
const e = d.slice();
e[1] = "y" as any;
print(String(e[1]), Object.is(d[1], -0), d.length, e.length, Number.isNaN(e[2]));
const f: f64[] = d.slice();
f.push(7);
print(f.join(), d.join(), Object.is(f[1], -0));
const g: f64[] = [1, 2, 3].slice(1);
g[0] = g[0] * 10;
print(g.join(), g.length);
