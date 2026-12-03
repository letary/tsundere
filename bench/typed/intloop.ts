// bench/intloop.js with declared types. A sum the original masks is wrapped with i32(...), which
// gives the same bits; the array elements are dynamic and pass the gate i32(a[i]).
function mix(n: i32): i32 {
  let s: i32 = 0;
  for (let i: i32 = 0; i < n; i++) {
    s = i32(s + (i ^ (i >> 3))) & 0xffff;
  }
  return s;
}

function fill(a: number[], n: i32) {
  for (let i: i32 = 0; i < n; i++) {
    a.push(i32(i * 13) & 1023);
  }
}

function sumArray(a: number[], n: i32): i32 {
  let s: i32 = 0;
  for (let i: i32 = 0; i < n; i++) {
    s = i32(s + i32(a[i])) & 0xfffffff;
  }
  return s;
}

function main() {
  const n: i32 = 1000000;
  const a: number[] = [];
  fill(a, n);
  let t: i32 = 0;
  for (let r: i32 = 0; r < 8; r++) {
    t = i32(i32(t + mix(n)) + sumArray(a, n)) & 0xffffff;
  }
  return t;
}
