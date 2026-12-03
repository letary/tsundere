// Arrays: literals, push (its result is the new length), reads in and out of range, writes in
// range and at `length` (an append), `length` as it changes.
const a = [];
print(a.length, a[0], a[-1]);
print(a.push(5), a.push(6, 7), a.push(), a.length);
print(a[0], a[1], a[2], a[3], a[-1], a[100]);
a[1] = 60;
a[a.length] = 8;
a[4] = 9;
print(a.length, a[1], a[3], a[4]);
const b = [1, 2, 3];
let sum = 0;
for (let i = 0; i < b.length; i++) sum += b[i];
print(sum, b.length);
for (let i = 0; i < 1000; i++) b.push(i);
print(b.length, b[3], b[1002], b[1003]);
// growing past several capacities while reading back
const g = [];
let ok = 0;
for (let i = 0; i < 5000; i++) {
  g.push(i * 3);
  if (g[i] === i * 3 && g.length === i + 1) ok++;
}
print(ok, g[4999], g[0]);
// writes through every index of a filled array
for (let i = 0; i < g.length; i++) g[i] = g[i] - i;
let check = 0;
for (let i = 0; i < g.length; i++) check += g[i];
print(check);
// mixed element kinds
const mixed = [1, 2.5, null, undefined, true, -0, 0 / 0];
print(mixed.length, mixed[0], mixed[1], mixed[2], mixed[3], mixed[4], 1 / mixed[5], mixed[6]);
// an index from arithmetic, from a variable, from a function call
function two() { return 2; }
const c = [10, 20, 30, 40];
let k = 1;
print(c[k + 1], c[two()], c[c.length - 1], c[k * 3], c[k - 2]);
// push through a stored method reference and on an array inside an object
const holder = { list: [] };
holder.list.push(1);
holder.list.push(holder.list.length);
print(holder.list.length, holder.list[0], holder.list[1]);
