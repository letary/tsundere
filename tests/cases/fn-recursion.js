// Recursion: plain, mutual, deep, through closures, building and consuming structures.
function fib(n) {
  if (n < 2) return n;
  return fib(n - 1) + fib(n - 2);
}
print(fib(0), fib(1), fib(10), fib(25));
function fact(n) { return n <= 1 ? 1 : n * fact(n - 1); }
print(fact(5), fact(12), fact(13), fact(20));
function isEven(n) { return n === 0 ? true : isOdd(n - 1); }
function isOdd(n) { return n === 0 ? false : isEven(n - 1); }
print(isEven(10), isOdd(10), isEven(7), isOdd(7));
function ack(m, n) {
  if (m === 0) return n + 1;
  if (n === 0) return ack(m - 1, 1);
  return ack(m - 1, ack(m, n - 1));
}
print(ack(1, 2), ack(2, 3), ack(3, 3));
function depth(n) { return n === 0 ? 0 : 1 + depth(n - 1); }
function sumTo(n) { return n === 0 ? 0 : n + sumTo(n - 1); }
print(depth(4000), sumTo(4000));
// (recursion of inner functions, which makes a cycle: fn-recursive-closures.js)
// build a tree recursively, then fold it
function tree(d) {
  if (d === 0) return null;
  return { l: tree(d - 1), r: tree(d - 1), v: d };
}
function total(t) { return t === null ? 0 : t.v + total(t.l) + total(t.r); }
function count(t) { return t === null ? 0 : 1 + count(t.l) + count(t.r); }
const t = tree(12);
print(total(t), count(t));
// gcd by recursion, with doubles
function gcd(a, b) { return b === 0 ? a : gcd(b, a % b); }
print(gcd(1071, 462), gcd(2147483646, 1073741823), gcd(1e15, 2.5e14));
