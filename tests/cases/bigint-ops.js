// Every binary operator of BigInts on values in the small form (below 2^64 in either sign), at its
// edges and past them, and on random values around the 64-bit boundary in both signs: each line is
// one pair, its results in radix 36 (a RangeError as its name). Then the unary operators, `++` /
// `--`, the shifts by 0, 1, 31, 32, 63, 64, 65, 127, 128, 1000 and the negative counts, and `**`.
let seed = 12345;
const rand32 = () => (seed = (Math.imul(seed, 1103515245) + 12345) >>> 0);
const rand = (bits) => {
  let x = 0n;
  for (let b = 0; b < bits; b += 32) x = (x << 32n) | BigInt(rand32());
  return x & ((1n << BigInt(bits)) - 1n);
};
const P = (k) => 1n << BigInt(k);
const base = [0n, 1n, 7n, P(32) + 1n, P(63) - 1n, P(63), P(64) - 1n, P(64), P(64) + 1n, P(96) - 1n, P(128) + 5n];
const values = [];
for (const v of base) {
  values.push(v);
  if (v !== 0n) values.push(-v);
}
for (let i = 0; i < 6; i++) {
  // Around 2^64: within 2^20 of it, either sign.
  const v = P(64) + rand(21) - P(20);
  values.push(rand32() & 1 ? v : -v);
}
const s = (x) => (typeof x === "bigint" ? x.toString(36) : String(x));
const op = (f) => {
  try {
    return s(f());
  } catch (e) {
    return e.name;
  }
};
for (const a of values) {
  for (const b of values) {
    print(s(a), s(b), op(() => a + b), op(() => a - b), op(() => a * b), op(() => a / b), op(() => a % b), op(() => a & b), op(() => a | b), op(() => a ^ b), a < b, a <= b, a == b, a === b);
  }
}
for (const a of values) {
  let x = a, y = a;
  x++;
  y--;
  print(s(a), s(-a), s(~a), s(x), s(y), s(++x), s(--y), !a, !!a, s(a ? a : 0n));
}
const counts = [0n, 1n, 31n, 32n, 63n, 64n, 65n, 127n, 128n, 1000n, -1n, -63n, -64n, -65n, -1000n, P(64), -P(64)];
for (const a of values) {
  print(s(a), counts.map((k) => op(() => a << k) + "/" + op(() => a >> k)).join(" "));
}
for (const a of [0n, 1n, -1n, 2n, -2n, 3n, -7n, P(32) - 1n, -(P(32) + 1n), P(64) - 1n]) {
  print(s(a), [0n, 1n, 2n, 3n, 7n, 8n, 13n, 31n, 63n, 64n, -1n].map((e) => op(() => a ** e)).join(" "));
}
// Compound assignments and the update of properties and elements.
const o = { x: 5n }, arr = [P(64)];
o.x += 3n;
o.x *= -2n;
o.x **= 3n;
o.x %= 1000n;
o.x <<= 70n;
o.x >>= 3n;
o.x &= ~0xffn;
o.x |= 0x5n;
o.x ^= 1n;
arr[0]++;
arr[0] -= 2n;
const old = arr[0]--;
print(s(o.x), o.x, arr[0], old, typeof old);
