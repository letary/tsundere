// Captured parameters: the closure sees the argument, writes go both ways, other parameters keep
// their values.
function firstCaptured(a, b) {
  const get = () => a;
  return get() + b;
}
function lastCaptured(a, b) {
  const get = () => b;
  return a + get() * 10;
}
print(firstCaptured(1, 2), lastCaptured(1, 2));
function middle(a, b, c) {
  const f = () => b * 100;
  return a + f() + c * 10;
}
print(middle(1, 2, 3));
function allCaptured(a, b, c) {
  const f = () => a * 100 + b * 10 + c;
  a = 7;
  return f();
}
print(allCaptured(1, 2, 3));
function writes(p, q) {
  const inc = () => {
    p += 10;
  };
  inc();
  inc();
  return p * 1000 + q;
}
print(writes(1, 5));
function missing(a, b) {
  const f = () => b;
  return f() === undefined ? a : -1;
}
print(missing(4));
// the everyday shape of it
function compose(f, g) { return (x) => f(g(x)); }
const inc = (x) => x + 1;
const dbl = (x) => x * 2;
print(compose(inc, dbl)(5), compose(dbl, inc)(5), compose(compose(inc, inc), dbl)(1));
