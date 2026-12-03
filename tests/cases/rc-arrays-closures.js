// Reference counts in arrays and closure cells: elements overwritten and released, arrays that
// grow (reallocate) while holding objects, cells that hold objects and are captured per
// iteration, arrays and closures dropped as a whole.
let big = [];
for (let i = 0; i < 10000; i++) big.push({ i: i, tag: [i] });
let s = 0;
for (let i = 0; i < big.length; i++) s += big[i].tag[0];
for (let i = 0; i < big.length; i++) big[i] = { i: -i };
for (let i = 0; i < big.length; i++) s += big[i].i;
big = null;
print(s);
const grid = [];
for (let r = 0; r < 100; r++) {
  const row = [];
  for (let c = 0; c < 100; c++) row.push({ v: r * c });
  grid.push(row);
}
let g = 0;
for (let r = 0; r < 100; r++) g += grid[r][r].v;
for (let r = 0; r < 100; r += 2) grid[r] = [];
print(g, grid[0].length, grid[1].length);
// cells created per iteration, each captured by a closure that is kept or dropped
const fs = [];
for (let i = 0; i < 1000; i++) {
  const obj = { v: i };
  let counter = 0;
  const f = () => {
    counter++;
    return obj.v + counter;
  };
  if (i % 100 === 0) fs.push(f);
  else f();
}
let fsum = 0;
for (let i = 0; i < fs.length; i++) fsum += fs[i]() + fs[i]();
print(fs.length, fsum);
// a closure that replaces the object in its own cell
function swapper() {
  let cur = { n: 0 };
  return () => {
    cur = { n: cur.n + 1, old: cur.n };
    return cur.n;
  };
}
const sw = swapper();
let last = 0;
for (let i = 0; i < 5000; i++) last = sw();
print(last);
// array literals holding objects, nested arrays dropped
let nest = 0;
for (let i = 0; i < 3000; i++) {
  const lit = [{ a: i }, [{ b: i }], [[{ c: i }]]];
  nest += lit[0].a + lit[1][0].b + lit[2][0][0].c;
}
print(nest);
