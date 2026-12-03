// Assignments and updates are expressions: their values, chained, inside conditions and calls,
// for each kind of storage (module slot, register, captured cell, property, element).
let ma;
let mb;
let mc;
ma = mb = mc = 5;
print(ma, mb, mc, (ma = 3), ma, (ma += 4), ma, (ma *= 2), ma);
function regs() {
  let a;
  let b;
  a = b = 7;
  print(a, b, (a -= 2), (b = a + 1), a, b);
  let n = 5;
  let loops = 0;
  while ((n = n - 1) > 0) loops++;
  print(n, loops);
  let x;
  if ((x = 0)) print(1);
  if ((x = 4)) print(x);
  const y = (x += 2) * 2;
  print(x, y, (x <<= 1), (x >>= 2), (x |= 8), (x &= 5), (x ^= 1));
}
regs();
function cells() {
  let a = 1;
  let b = 1;
  const read = () => a * 10 + b;
  a = b = 4;
  print(read(), (a += 1), read(), (b = a * 2), read());
  print(a++, a, ++a, b--, --b, read());
}
cells();
const o = { p: 1, q: { r: 2 } };
print((o.p = 7), o.p, (o.q.r += 3), o.q.r, (o.p = o.q.r = 1), o.p, o.q.r);
print(o.p++, ++o.p, o.p--, --o.p, o.p);
const arr = [1, 2, 3];
print((arr[0] = 9), (arr[1] += 10), (arr[2] *= arr[1]), arr[0], arr[1], arr[2]);
print(arr[0]++, ++arr[0], arr[0]--, --arr[0], arr[0]);
// assignment expressions as arguments
function sum3(p, q, r) { return p + q + r; }
let s = 0;
print(sum3((s = 1), (s += 1), s), s);
// postfix / prefix as array indices
const idx = [10, 20, 30, 40];
let i = 0;
print(idx[i++], idx[i++], idx[++i], i);
