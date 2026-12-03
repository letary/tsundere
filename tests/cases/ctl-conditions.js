// && || ! and comparisons as conditions (compiled to jumps): short-circuit order, negation,
// truthiness of every kind of value.
let log = [];
function t(id, v) {
  log.push(id);
  return v;
}
function trace() {
  let s = 0;
  for (let i = 0; i < log.length; i++) s = s * 10 + log[i];
  log = [];
  return s;
}
let r = 0;
if (t(1, 0) && t(2, 1)) r += 1;
if (t(3, 1) || t(4, 1)) r += 2;
if (t(5, 0) || t(6, 0)) r += 4;
if (!(t(7, 1) && t(8, 0))) r += 8;
if (!t(9, 0) && !t(1, 0)) r += 16;
print(r, trace());
function test(a, b, c) {
  let m = 0;
  if (a && b || c) m |= 1;
  if (a || b && c) m |= 2;
  if ((a || b) && c) m |= 4;
  if (!(a && b) || c) m |= 8;
  if (!a && !b && !c) m |= 16;
  if (!(a || b || c)) m |= 32;
  if (a ? b : c) m |= 64;
  if (!(a ? !b : !c)) m |= 128;
  return m;
}
let all = 0;
for (let a = 0; a < 2; a++) for (let b = 0; b < 2; b++) for (let c = 0; c < 2; c++) all = all * 7 + test(a, b, c);
print(all);
// truthiness
const values = [0, 1, -1, 0.5, 0 / 0, -0, null, undefined, true, false, {}, [], () => 0];
let bits = 0;
for (let i = 0; i < values.length; i++) {
  if (values[i]) bits += 1 << i;
}
print(bits);
// comparisons combined in loop tests
let i = 0;
let j = 10;
while (i < 10 && !(j <= 3)) {
  i++;
  j--;
}
print(i, j);
let n = 0;
for (let a = 0; a < 5 || n < 3; a++) n++;
print(n);
