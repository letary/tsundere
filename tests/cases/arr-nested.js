// Arrays of arrays, arrays of objects, objects holding arrays; a grid filled and folded.
const n = 8;
const grid = [];
for (let y = 0; y < n; y++) {
  const row = [];
  for (let x = 0; x < n; x++) row.push(y * n + x);
  grid.push(row);
}
let diag = 0;
let anti = 0;
for (let i = 0; i < n; i++) {
  diag += grid[i][i];
  anti += grid[i][n - 1 - i];
}
print(grid.length, grid[3].length, grid[7][7], diag, anti);
// transpose into a fresh grid
const t = [];
for (let x = 0; x < n; x++) {
  t.push([]);
  for (let y = 0; y < n; y++) t[x].push(grid[y][x]);
}
print(t[0][7], t[7][0], t[2][5] === grid[5][2]);
// matrix product of small matrices
function matmul(p, q) {
  const r = [];
  for (let i = 0; i < p.length; i++) {
    const row = [];
    for (let j = 0; j < q[0].length; j++) {
      let s = 0;
      for (let k = 0; k < q.length; k++) s += p[i][k] * q[k][j];
      row.push(s);
    }
    r.push(row);
  }
  return r;
}
const m = matmul([[1, 2], [3, 4], [5, 6]], [[7, 8, 9], [10, 11, 12]]);
print(m.length, m[0].length, m[0][0], m[1][1], m[2][2], m[2][0]);
// jagged arrays and arrays of objects
const jag = [[], [1], [1, 2], [1, 2, 3]];
let cells = 0;
for (let i = 0; i < jag.length; i++) cells += jag[i].length;
print(cells, jag[3][2], jag[0][0]);
const people = [{ age: 30, kids: [1, 2] }, { age: 40, kids: [] }, { age: 50, kids: [3] }];
let ages = 0;
let kids = 0;
for (let i = 0; i < people.length; i++) {
  ages += people[i].age;
  kids += people[i].kids.length;
  people[i].kids.push(i);
}
print(ages, kids, people[1].kids[0], people[0].kids.length);
// the same inner array referenced twice
const inner = [1];
const outer = [inner, inner];
outer[0].push(2);
print(outer[1].length, outer[1][1], outer[0] === outer[1]);
const deep = [[[[7]]]];
print(deep[0][0][0][0], deep[0][0][0].length);
