// Default parameter values: evaluated at each call (a fresh object each time), left to right, only
// for undefined (not null or a missing-but-passed false), seeing earlier parameters, throwing on
// later ones (their dead zone), closures in defaults capturing parameters, a default that calls a
// function, defaults on arrows and methods, a captured parameter with a default, and `length`
// (the parameters before the first default).
let calls = 0;
function counter() {
  calls++;
  return calls;
}
function f(a, b = a + 1, c = b * 2, d = counter()) {
  return [a, b, c, d].join();
}
print(f(1), f(1, 5), f(1, undefined, 0), f(1, null, null, null), calls);
function fresh(o = {}) {
  o.n = (o.n || 0) + 1;
  return o.n;
}
print(fresh(), fresh(), fresh({ n: 10 }));
function falsy(x = "dflt") {
  return x;
}
print(falsy(0), falsy(""), falsy(false), falsy(null), falsy(undefined), falsy());
function tdz(a = b, b = 1) {
  return a + b;
}
try {
  tdz();
} catch (e) {
  print(e.name);
}
print(tdz(5));
function self(a = a) {
  return a;
}
try {
  self();
} catch (e) {
  print(e.name);
}
// A closure in a default captures a parameter (a cell), before and after the body changes it.
function closure(x, get = () => x) {
  const before = get();
  x = "changed";
  return before + " " + get();
}
print(closure("orig"));
function captured(n = 3) {
  const fs = [];
  for (let i = 0; i < n; i++) fs.push(() => i * n);
  n = 100;
  return fs.map((g) => g()).join();
}
print(captured(), captured(2));
const arrow = (x, y = x * 10) => x + y;
print(arrow(1), arrow(1, 2));
const obj = {
  v: 5,
  m: function (k = this.v) {
    return k;
  },
};
print(obj.m(), obj.m(7));
print(f.length, fresh.length, falsy.length, arrow.length, ((a, b, c = 1, d) => 0).length);
// A default sees the parameters, not the body's declarations of the same name.
const x = "outer";
function shadow(a = typeof x) {
  let x = "inner";
  return a + " " + x;
}
print(shadow());
// Defaults are evaluated per call, also recursively.
function depth(n, acc = []) {
  acc.push(n);
  return n > 0 ? depth(n - 1, acc) : acc.join();
}
print(depth(3), depth(1));
