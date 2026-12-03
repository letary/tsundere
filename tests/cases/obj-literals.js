// Object literals: the same keys in different orders, shorthand, computed values, quoted keys,
// many properties, literals inside literals, values evaluated in order.
const a = { x: 1, y: 2, z: 3 };
const b = { z: 3, y: 2, x: 1 };
const c = { y: 2, x: 1, z: 3 };
print(a.x + a.y * 10 + a.z * 100, b.x + b.y * 10 + b.z * 100, c.x + c.y * 10 + c.z * 100);
function readAll(o) { return o.x * 100 + o.y * 10 + o.z; }
print(readAll(a), readAll(b), readAll(c), readAll(a));
const x = 4;
const y = 5;
const s = { x, y, sum: x + y, prod: x * y, neg: -x };
print(s.x, s.y, s.sum, s.prod, s.neg);
const q = { "quoted": 1, "with space": 2, plain: 3 };
print(q.quoted, q["with space"], q.plain);
const big = {
  p0: 0, p1: 1, p2: 2, p3: 3, p4: 4, p5: 5, p6: 6, p7: 7, p8: 8, p9: 9,
  p10: 10, p11: 11, p12: 12, p13: 13, p14: 14, p15: 15, p16: 16, p17: 17, p18: 18, p19: 19,
  p20: 20, p21: 21, p22: 22, p23: 23, p24: 24, p25: 25, p26: 26, p27: 27, p28: 28, p29: 29,
};
print(big.p0, big.p9, big.p10, big.p19, big.p29, big.p15 + big.p16);
big.p29 = -29;
big.extra = 30;
print(big.p29, big.extra, big.p28);
const nested = { a: { b: { c: 1 }, d: [1, 2, { e: 3 }] }, f: null, g: undefined, h: true };
print(nested.a.b.c, nested.a.d[2].e, nested.f, nested.g, nested.h, nested.a.d.length);
// property values are evaluated in source order
let seq = 0;
function tag(v) {
  seq = seq * 10 + v;
  return v;
}
const ordered = { c: tag(3), a: tag(1), b: tag(2) };
print(seq, ordered.a, ordered.b, ordered.c);
// a literal in a loop: every iteration is a new object
const made = [];
for (let i = 0; i < 3; i++) made.push({ i: i });
made[0].i = 100;
print(made[0].i, made[1].i, made[2].i, made[0] === made[1]);
