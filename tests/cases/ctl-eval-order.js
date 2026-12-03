// Operands are evaluated left to right, and a left operand's value is taken before the right
// operand runs, also when the right one assigns the same variable. Comparisons, arithmetic,
// compound assignment, calls; for locals in registers, module slots and captured cells.
let seq = 0;
function tag(v) {
  seq = seq * 10 + v;
  return v;
}
function regs() {
  let a = 1;
  print(a < (a = 5), a);
  a = 1;
  print(a > (a = 0), a);
  a = 1;
  print(a === (a = 1), a <= (a = 0), a >= (a = 0), a);
  a = 2;
  print(a + (a = 10), a);
  a = 2;
  print(a - a++, a, a * ++a, a);
  a = 3;
  print((a = 1) < a, a);
  let x = 1;
  x += x++;
  print(x);
  x = 1;
  x = x++;
  print(x);
  x = 1;
  x = x++ + x;
  print(x);
  x = 5;
  x -= (x = 1);
  print(x);
  x = 5;
  x *= x--;
  print(x);
}
regs();
let g = 1;
print(g < (g = 5), g, g + (g = 1), g);
function cells() {
  let c = 1;
  const set = (v) => (c = v);
  print(c < set(5), c, c + set(1), c, c - c++, c);
}
cells();
// a constant on the left is moved to the right: the other side still runs exactly once
seq = 0;
print(5 < tag(7), 5 > tag(3), 2 === tag(2), seq);
// the swapped register forms (> and >=) keep the source order
seq = 0;
print(tag(1) > tag(2), tag(3) >= tag(4), tag(5) < tag(6), tag(7) <= tag(8), seq);
// arithmetic and argument order
seq = 0;
print(tag(1) - tag(2) * tag(3), seq);
function three(p, q, r) { return p * 100 + q * 10 + r; }
let i = 1;
print(three(i++, i++, i), i);
seq = 0;
print(three(tag(4), tag(5), tag(6)), seq);
// the callee and the receiver are evaluated before the arguments
let callee = (x) => x + 1;
function swapCallee() {
  callee = (x) => x * 100;
  return 5;
}
print(callee(swapCallee()), callee(5));
function local() {
  let f = (x) => x + 1;
  const r = f((f = (x) => x * 100) && 5);
  return r * 1000 + f(5);
}
print(local());
const r1 = { v: 1, get: function (k) { return this.v * 10 + k; } };
const r2 = { v: 2, get: function (k) { return this.v * 100 + k; } };
let recv = r1;
function swapRecv() {
  recv = r2;
  return 3;
}
print(recv.get(swapRecv()), recv.get(3));
