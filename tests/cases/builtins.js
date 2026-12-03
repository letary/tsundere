// The globals: Math.sqrt (ints, doubles, edge values, extra and missing arguments), print with
// no and with mixed arguments, now() (monotonic, a number).
print(Math.sqrt(4), Math.sqrt(2), Math.sqrt(0.25), Math.sqrt(1e10), Math.sqrt(2147483647));
print(Math.sqrt(-1), Math.sqrt(0), 1 / Math.sqrt(-0), Math.sqrt(1 / 0), Math.sqrt(0 / 0));
print(Math.sqrt(16) === 4, Math.sqrt(2) * Math.sqrt(2), Math.sqrt(2) * Math.sqrt(2) === 2);
print(Math.sqrt(), Math.sqrt(9, 16), Math.sqrt(Math.sqrt(256)));
const s = Math.sqrt;
const m = Math;
print(s(49), m.sqrt(64), s === Math.sqrt);
let total = 0;
for (let i = 0; i < 100; i++) total += Math.sqrt(i);
print(total);
function hyp(x, y) { return Math.sqrt(x * x + y * y); }
print(hyp(3, 4), hyp(5, 12), hyp(1, 1));
print();
print(undefined, null, true, false, -1, 0.5);
const out = print(1);
print(out);
const t0 = now();
let spin = 0;
for (let i = 0; i < 100000; i++) spin += i;
const t1 = now();
print(t1 >= t0, t1 - t0 >= 0, t0 >= 0, t1 === t1, spin);
