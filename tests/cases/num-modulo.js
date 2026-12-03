// %: the int32 fast path is only x >= 0, y > 0; everything else is fmod on doubles. The sign of
// the result is the dividend's; 1 / r shows a -0.
const xs = [7, -7, 7, -7, 0, 5, -5, 2147483647, -2147483648, -2147483648, -2147483648, 6, -6, 0];
const ys = [3, 3, -3, -3, 5, 0, 0, 2, -1, 2, 2147483647, 3, 3, -1];
for (let i = 0; i < xs.length; i++) {
  const r = xs[i] % ys[i];
  print(xs[i], ys[i], r, 1 / r);
}
// with a constant divisor (ModK)
function m3(x) { return x % 3; }
function mneg(x) { return x % -4; }
function m0(x) { return x % 0; }
print(m3(10), m3(-10), m3(0), m3(-3), mneg(10), mneg(-10), m0(5), m0(-5));
// doubles
const inf = 1 / 0;
print(5.5 % 2, -5.5 % 2, 5 % 2.5, 5.25 % -2, 0.3 % 0.1, 1e17 % 7);
print(inf % 2, 2 % inf, -2 % inf, 2 % -inf, (0 / 0) % 2, 2 % (0 / 0));
// compound
let k = 100;
k %= 7;
print(k);
k %= -1;
print(k, 1 / k);
let n = -100;
n %= 7;
print(n);
