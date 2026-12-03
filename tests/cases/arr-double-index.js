// An index that is a double: an integral one is the same element as the int, anything else
// (fractional, negative, NaN, huge) is not an element.
const a = [10, 20, 30, 40];
const two = 4 / 2;
print(a[two], a[6 / 3], a[1.0], a[3 / 3], a[0.5], a[1.5], a[-0], a[-1], a[1e10], a[0 / 0], a[1 / 0]);
a[two] = 300;
a[1 / 1] = 200;
print(a[2], a[1]);
a[a.length / 1] = 50;
a[10 / 2] = 60;
print(a.length, a[4], a[5]);
let sum = 0;
for (let i = 0; i < a.length; i += 0.5) {
  const v = a[i];
  if (v !== undefined) sum += v;
}
print(sum);
const half = 0.5;
let idx = 0;
for (let i = 0; i < 4; i++) idx += half;
print(a[idx], idx);
// -0 as an index reads and writes element 0
const z = -0;
a[z] = 1;
print(a[0], a[z]);
