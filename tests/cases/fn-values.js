// Functions as values: stored, passed, returned, called through any expression.
function add(a, b) { return a + b; }
function mul(a, b) { return a * b; }
const ops = [add, mul, (a, b) => a - b, function (a, b) { return a / b; }];
let r = 0;
for (let i = 0; i < ops.length; i++) r = r * 100 + ops[i](12, 4);
print(r);
function apply(f, x, y) { return f(x, y); }
print(apply(add, 2, 3), apply(mul, 2, 3), apply((a, b) => a * 10 + b, 2, 3));
// (compose(f, g), which captures both parameters: closure-captured-param.js)
const inc = (x) => x + 1;
const dbl = (x) => x * 2;
print(inc(dbl(5)), dbl(inc(5)));
function adder(n) { return (x) => x + n; }
print(adder(3)(4), adder(-1)(adder(10)(0)));
function curry3(a) { return (b) => (c) => a * 100 + b * 10 + c; }
print(curry3(1)(2)(3));
// immediately invoked
print((function () { return 42; })(), ((x) => x * x)(9), (() => ({ v: 7 }))().v);
// arrow bodies: expression, block, object literal
const e1 = (x) => x + 1;
const e2 = (x) => {
  const y = x * 2;
  return y + 1;
};
const e3 = (x) => ({ x: x, y: x * 2 });
const e4 = () => {};
print(e1(1), e2(1), e3(4).y, e4());
// a function value in an object, called as a plain function and as a method
const holder = { f: add, g: (x) => x * 3 };
const f = holder.f;
print(holder.f(1, 2), f(3, 4), holder.g(5));
// callbacks over an array
function map(arr, fn) {
  const out = [];
  for (let i = 0; i < arr.length; i++) out.push(fn(arr[i], i));
  return out;
}
function reduce(arr, fn, init) {
  let acc = init;
  for (let i = 0; i < arr.length; i++) acc = fn(acc, arr[i]);
  return acc;
}
const squares = map([1, 2, 3, 4], (v) => v * v);
print(squares.length, reduce(squares, add, 0), reduce(map(squares, (v, i) => v * i), (a, b) => (a > b ? a : b), 0));
// a function returned from a loop, chosen by index
function choose(k) {
  const fs = [];
  for (let i = 0; i < 4; i++) {
    const j = i;
    fs.push(() => j * k);
  }
  return fs;
}
const chosen = choose(5);
print(chosen[0](), chosen[3](), choose(2)[2]());
