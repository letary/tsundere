// && || ?? ?: ?. , ! void as statements (a minifier's `a && b()`, `a ? b() : c()`, `!function(){}()`):
// control flow with no value made. What runs, in what order, and what is skipped; a constant
// branch; `return void 0`.
let log = [];
function t(id, v) {
  log.push(id);
  return v;
}
function trace() {
  const s = log.join("");
  log = [];
  return s;
}
t("a", 1) && t("b", 0);
t("c", 0) && t("d", 1);
t("e", 0) || t("f", 1);
t("g", 1) || t("h", 1);
t("i", null) ?? t("j", 1);
t("k", 0) ?? t("l", 1);
t("m", 1) ? t("n", 1) : t("o", 1);
t("p", 0) ? t("q", 1) : t("r", 1);
t("s", 1) ? t("t", 1) : 0;
t("u", 0) ? t("v", 1) : 0;
t("w", 1) ? 0 : t("x", 1);
t("y", 0) ? 0 : t("z", 1);
print(trace());
(t("1"), t("2"), t("3") && t("4", 1));
!function () {
  t("5");
}();
void t("6");
!t("7", 0) && t("8");
t("9", 1) && 0;
t("0", 0) || "";
print(trace());
const x = 3;
x === 3 && t("A");
x !== 3 && t("B");
x > 2 || t("C");
(x < 2 || x > 5) && t("D");
x === 3 && (t("E", 0) || t("F", 1)) && t("G");
!(x === 3) || t("H");
void 0 === t("I", void 0) && t("J");
print(trace());
const o = { m(v) { t("m" + v); return this; }, n: null };
o.m(1)?.m(2);
o.n?.m(3);
o.n?.m(4).m(5);
o?.m(6).n?.m(7);
o.q?.[t("K")];
o.m?.(8);
o.n?.(9);
print(trace());
// as the last part of a comma and in loop updates
let i = 0;
for (let j = 0; j < 3; j++, j === 2 && t("L"), i++) i < 1 ? t("M") : t("N");
print(i, trace());
// statements inside functions: a directive and constants are nothing
function f(a) {
  "use strict";
  0;
  a && t("O");
  return void 0;
}
function* g(a) {
  a || t("P");
  return void 0;
}
print(f(1), [...g(0)], trace());
async function* ag() {
  return void 0;
}
const order = [];
ag().next().then((r) => order.push("ag " + r.done + " " + r.value));
Promise.resolve()
  .then(() => order.push("p1"))
  .then(() => order.push("p2"))
  .then(() => order.push("p3"))
  .then(() => order.push("p4"))
  .then(() => print(order.join(", ")));
