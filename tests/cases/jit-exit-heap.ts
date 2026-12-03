// @jit: sumElems, fillHalves, sumProps, grid
// Compiled code leaves at an array element read, an element write and a property read inside
// typed loops. The arrays and objects arrive as parameters; some are copied into registers
// compiled code writes, so the exit stores heap values (with a count of their own).
function sumElems(a: number[], n: i32): f64 {
  let s: f64 = 0;
  let w: f64 = 1;
  for (let i: i32 = 0; i < n; i++) {
    w = w * 1.5;
    s = s + f64(a[i]) * w;
  }
  return s;
}
const arr = [3, 1.5, -2, 8, 0.25];
print(sumElems(arr, 0), sumElems(arr, 1), sumElems(arr, 5));
function fillHalves(a: number[], n: i32): i32 {
  let k: i32 = 0;
  for (let i: i32 = 0; i < n; i++) {
    k = k ^ i;
    a[i] = i * 0.5 + k;
  }
  return k;
}
const halves: number[] = [];
print(fillHalves(halves, 6), halves.length, halves[0], halves[5]);
// a typed loop first, then an object held in a register across a loop that reads its properties
function sumProps(p: { x: number; y: number }, n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s = s + i * 0.5;
  const q = p;
  let t: f64 = s;
  for (let i: i32 = 0; i < n; i++) t = t + f64(q.x) - f64(q.y) * i;
  return t;
}
print(sumProps({ x: 2, y: 0.5 }, 3), sumProps({ x: 1, y: 1 }, 0), sumProps({ x: -1, y: 0.25 }, 10));
// nested arrays: rows held in registers, a fresh object per call
function grid(rows: number[][], n: i32, m: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const row = rows[i];
    for (let j: i32 = 0; j < m; j++) s = s * 0.5 + f64(row[j]);
  }
  return s;
}
const rows = [
  [1, 2, 3],
  [4, 5, 6],
  [7, 8.5, 9],
];
let g: f64 = 0;
for (let r: i32 = 0; r < 200; r++) g = g + grid(rows, 3, 3) + grid([[r, 1], [2, r]], 2, 2);
print(grid(rows, 0, 3), grid(rows, 3, 3), g);
