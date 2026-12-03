// Integer loops with no calls and no heap in the inner loop: counters, bit operations, an array
// walked by index. Every value stays an int32.
function mix(n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s = (s + (i ^ (i >> 3))) & 0xffff;
  }
  return s;
}

function fill(a, n) {
  for (let i = 0; i < n; i++) {
    a.push((i * 13) & 1023);
  }
}

function sumArray(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s = (s + a[i]) & 0xfffffff;
  }
  return s;
}

function main() {
  const n = 1000000;
  const a = [];
  fill(a, n);
  let t = 0;
  for (let r = 0; r < 8; r++) {
    t = (t + mix(n) + sumArray(a, n)) & 0xffffff;
  }
  return t;
}
