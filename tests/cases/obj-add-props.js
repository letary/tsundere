// Properties added after creation: past a literal's inline slots into the overflow array, which
// grows; read back through cached and uncached sites, overwritten, in different orders.
function build(n) {
  const o = { a: 1, b: 2 };
  for (let i = 0; i < n; i++) {
    if (i === 0) o.p0 = 100;
    if (i === 1) o.p1 = 101;
    if (i === 2) o.p2 = 102;
    if (i === 3) o.p3 = 103;
    if (i === 4) o.p4 = 104;
    if (i === 5) o.p5 = 105;
    if (i === 6) o.p6 = 106;
    if (i === 7) o.p7 = 107;
    if (i === 8) o.p8 = 108;
    if (i === 9) o.p9 = 109;
  }
  return o;
}
const o = build(10);
print(o.a, o.b, o.p0, o.p1, o.p2, o.p3, o.p4, o.p5, o.p6, o.p7, o.p8, o.p9);
o.p4 = -4;
o.a = -1;
o.p9 += 1;
o.p0++;
print(o.a, o.p0, o.p4, o.p9, o.missing);
const short = build(3);
print(short.p2, short.p3, short.p9);
// an empty literal grown one property at a time
const e = {};
e.k1 = 1;
e.k2 = 2;
e.k3 = 3;
e.k4 = 4;
e.k5 = 5;
e.k6 = 6;
e.k7 = 7;
e.k8 = 8;
e.k9 = 9;
e.k10 = 10;
e.k11 = 11;
e.k12 = 12;
e.k13 = 13;
e.k14 = 14;
e.k15 = 15;
e.k16 = 16;
e.k17 = 17;
let sum = 0;
for (let r = 0; r < 3; r++) sum += e.k1 + e.k5 + e.k9 + e.k13 + e.k17;
print(sum, e.k16, e.k8);
// the same names added in a different order give equal values
const f = {};
f.k3 = 3;
f.k1 = 1;
f.k2 = 2;
const g = {};
g.k1 = 1;
g.k2 = 2;
g.k3 = 3;
print(f.k1 * 100 + f.k2 * 10 + f.k3, g.k1 * 100 + g.k2 * 10 + g.k3);
// adding properties that hold objects, then replacing them
const holder = { first: { v: 1 } };
holder.second = { v: 2 };
holder.third = { v: 3 };
holder.second = { v: 20 };
holder.first = holder.third;
print(holder.first.v, holder.second.v, holder.third.v, holder.first === holder.third);
// property names that look like keywords or indices
const kw = { if: 1, for: 2, length: 3, push: 4 };
kw.while = 5;
kw.return = 6;
print(kw.if, kw.for, kw.length, kw.push, kw.while, kw.return);
