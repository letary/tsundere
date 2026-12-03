// Nested loops with break / continue at each level, loops without a test, empty bodies,
// loops that never run, and counters on every kind of storage.
let pairs = 0;
let sum = 0;
for (let i = 0; i < 10; i++) {
  if (i === 7) break;
  if (i % 2 === 1) continue;
  for (let j = 0; j < 10; j++) {
    if (j > i) break;
    if (j === 2) continue;
    pairs++;
    sum += i * 10 + j;
  }
}
print(pairs, sum);
let k = 0;
let steps = 0;
while (true) {
  k++;
  if (k > 100) break;
  if (k % 3 !== 0) continue;
  let inner = 0;
  while (inner < k) {
    inner += 7;
    if (inner > 50) break;
    steps++;
  }
}
print(k, steps);
let n = 0;
for (;;) {
  if (++n >= 5) break;
}
print(n);
let e = 0;
for (let i = 0; i < 1000; i++);
for (e = 10; e > 0; e -= 3) {}
print(e);
let never = 0;
for (let i = 0; i < 0; i++) never++;
while (false) never++;
for (let i = 10; i < 5; i++) never++;
print(never);
// continue in a for runs the update; in a while it does not exist, so the body steps itself
let odd = 0;
for (let i = 0; i < 20; i++) {
  if (i % 2 === 0) continue;
  odd += i;
}
let w = 0;
let wsum = 0;
while (w < 20) {
  w++;
  if (w % 2 === 0) continue;
  wsum += w;
}
print(odd, wsum);
// a loop in a function with the counter, the bound and the total in a closure
function triangle(limit) {
  let t = 0;
  let i = 0;
  const step = () => {
    t += i;
    i++;
  };
  while (i <= limit) step();
  return t;
}
print(triangle(100), triangle(0), triangle(-1));
// three levels with breaks at each
let found = 0;
for (let a = 1; a < 30; a++) {
  for (let b = a; b < 30; b++) {
    for (let c = b; c < 30; c++) {
      if (a * a + b * b === c * c) {
        found = found * 100 + c;
        break;
      }
      if (c * c > a * a + b * b) break;
    }
    if (found > 1000000) break;
  }
  if (found > 1000000) break;
}
print(found);
