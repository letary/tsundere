// `**` and `**=` (Number::exponentiate: NaN exponents and ±1 to an infinite power are NaN, -0 and
// infinities, right associativity, strings converted), the comma operator (every part evaluated,
// the last one's value, in a for update and a condition), and `void`.
print(2 ** 10, 2 ** -1, (-2) ** 3, 2 ** 0.5, 0 ** 0, (-8) ** (1 / 3), 10 ** 21);
print(1 ** (1 / 0), (-1) ** (1 / 0), 1 ** (0 / 0), (0 / 0) ** 0, 0 ** -1, (-0) ** -1, (-0) ** 3);
print(2 ** 3 ** 2, (2 ** 3) ** 2, "3" ** "2", 4 ** "0.5", true ** 5);
let x = 3;
x **= 2;
print(x);
const o = { v: 2 };
o.v **= 3;
const arr = [5];
arr[0] **= 2;
print(o.v, arr[0]);
let i = 0;
const r = (i++, i++, i * 10);
print(r, i);
let s = "";
for (let a = 0, b = 10; a < b; a++, b--) s += a + "" + b + " ";
print(s.slice(0, s.length - 1));
let n = 0;
while ((n++, n < 3)) {}
print(n);
let y = 1;
y = (y = 5, y + 1);
print(y);
print(void 0, void "x", typeof void 0);
let called = false;
void (called = true);
print(called);
