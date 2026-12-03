// && || ?: as values: the result is an operand, not a boolean; the right side runs only when
// needed. Into a fresh temporary, into a local that is also an operand, into a property.
let calls = 0;
function t(v) {
  calls++;
  return v;
}
print(1 && 2, 0 && 2, 1 || 2, 0 || 2, null || 0, undefined && 1, 0 || null, 5 && 0);
print(t(0) && t(1), calls);
print(t(1) || t(2), calls);
print(t(1) && t(0) && t(3), calls);
print(t(0) || t(0) || t(7), calls);
const o = { v: 3 };
const o2 = o && o.v;
print(o2, (o || 0) === o, (null || o).v, (o && null) === null);
// into a variable that appears on its own right side
let x = 5;
x = x && x + 1;
print(x);
x = 0;
x = x || x + 10;
print(x);
x = x > 5 ? x - 5 : x + 5;
print(x);
x = x === 5 ? (x = 7) && x * 2 : x;
print(x);
let y = null;
y = y || { v: 9 };
print(y.v);
// ?: nested, as an operand, with side effects in the branches only when taken
const a = 3;
print(a > 2 ? a > 4 ? 1 : 2 : 3, a < 2 ? 1 : a < 4 ? 2 : 3, (a > 2 ? 10 : 20) + 1);
calls = 0;
const r = a > 2 ? t(1) : t(2);
print(r, calls);
// the results stored in objects and arrays
const box = { p: 0 && 1, q: 0 || 1, r: a > 1 ? a : -a };
const arr = [1 && 0, null || 4, a < 1 ? 1 : 2];
print(box.p, box.q, box.r, arr[0], arr[1], arr[2]);
// in a function return and as arguments
function pick(c, u, v) { return c ? u : v; }
function firstTruthy(u, v, w) { return u || v || w; }
print(pick(1, 2, 3), pick(0, 2, 3), firstTruthy(0, 0, 9), firstTruthy(0, 4, 9), firstTruthy(0, null, undefined));
