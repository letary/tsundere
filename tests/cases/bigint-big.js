// Values of thousands of digits: products, quotients and remainders of numbers of several thousand
// bits (Knuth's division, including divisors whose top limb is all ones), powers, square roots by
// Newton's method, gcd, the bitwise operators on huge negative values, shifts, text in radix 10, 16
// and 7 and back.
let f = 1n;
for (let i = 1n; i <= 1000n; i++) f *= i;
print(f.toString().length, f.toString().slice(0, 40), f % 1000000007n);
print(f);
const t = 3n ** 5000n;
print(t.toString().length, t % 998244353n, t.toString(16).length, t.toString(7).slice(-30));
const q = f / t, r = f % t;
print(q.toString().length, r.toString().length, q * t + r === f, r >= 0n, r < t);
print(q, r);
// Divisors whose top limbs are all ones, and a quotient digit that needs the add-back step.
const ones = (1n << 512n) - 1n;
for (const d of [ones, ones << 64n, (ones << 128n) + 1n, (1n << 1023n) + (1n << 512n) - 1n, 3n ** 600n]) {
  for (const n of [f, -f, t, f * f + 12345n, (ones << 1000n) + ones]) {
    const a = n / d, b = n % d;
    print(a * d + b === n, String(a).length, String(b).slice(0, 20), (-n / d) === -a, (-n % d) === -b);
  }
}
let fa = 0n, fb = 1n;
for (let i = 0; i < 10000; i++) [fa, fb] = [fb, fa + fb];
print(fa.toString().length, fa % 1000000009n, fa.toString(36).slice(0, 30));
// Newton's square root of 2 * 10^2000, and gcd.
const isqrt = (n) => {
  if (n < 2n) return n;
  let x = 1n << (BigInt(n.toString(2).length) / 2n + 1n);
  for (;;) {
    const y = (x + n / x) >> 1n;
    if (y >= x) return x;
    x = y;
  }
};
const root = isqrt(2n * 10n ** 2000n);
print(root.toString().slice(0, 60), root * root <= 2n * 10n ** 2000n, (root + 1n) ** 2n > 2n * 10n ** 2000n);
const gcd = (a, b) => {
  while (b !== 0n) [a, b] = [b, a % b];
  return a;
};
print(gcd(f, t), gcd(f, 2n ** 3000n) === 2n ** 994n, gcd(fa, fb));
// Bitwise operators and shifts on huge values of both signs.
const x = -(f >> 100n), y = t << 37n;
print((x & y) % 1000003n, (x | y) % 1000003n, (x ^ y) % 1000003n, (~x) === -x - 1n, (x & -1n) === x, (x | 0n) === x, (x ^ x) === 0n);
print((x >> 3000n), (x >> 30000n), (-x >> 3000n) === 0n, (y << 5000n) >> 5000n === y, BigInt.asUintN(300, x) % 1000003n, BigInt.asIntN(300, y) % 1000003n);
// Text and back.
for (const v of [f, -t, fa, root]) {
  print(BigInt(String(v)) === v, BigInt("0x" + v.toString(16).replace("-", "")) === (v < 0n ? -v : v), BigInt("0b" + (v < 0n ? -v : v).toString(2)) === (v < 0n ? -v : v), Number(v), String(v).length);
}
