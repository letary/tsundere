// Comparisons and `!` as values (a boolean, written first into a temporary), and `&&` / `||`
// whose left side is one: its value when it decides is false / true. Into temporaries, call
// arguments, literals, and locals the right side reads.
let calls = 0;
function t(v) {
  calls++;
  return v;
}
const a = 1;
const b = 2;
print(a < b, a > b, a === 1, a !== 1, a == "1", a != "1", !a, !!a, !t(0), !!t(""), calls);
print([a < b, b <= a, !b], { p: a >= b, q: !(a < b) }.q, String(a === b), t(a > 0) === true);
print(a < b && "yes", a > b && "yes", a < b || "no", a > b || "no", !a && t("x"), !a || t("y"), calls);
print((a === 1 && b === 2) || t("z"), (a === 2 || b === 1) && t("w"), a === 1 && b === 2 && "both", calls);
let v = 5;
v = v > 1 && v - 1;
print(v);
v = v < 1 || v + 10;
print(v);
v = !v && v;
print(v);
v = v === false || v;
print(v);
let w = a < b && (v = 7) && v * 2;
print(w, v);
function f(x, y) {
  return x < y && y - x;
}
function g(x) {
  return !x || x.length === 0;
}
print(f(1, 3), f(3, 1), g(null), g([]), g([1]), g(""));
const xs = [3, 1, 2].map((x) => x > 1 && x * 10);
print(xs, [0, 1, 2].filter((x) => x !== 1 || x === 0).length);
let r = 0;
for (let i = 0; i < 4; i++) r += i % 2 === 0 && i > 0 ? 100 : 1;
print(r);
