// `return a ? b : c` returns from each branch (a minifier's `if (a) return b; return c;`): the
// value of the branch taken, nested, `void 0`, with effects in the test and the branches, in an
// arrow's body, a generator, a derived constructor, and where a `finally` or a loop's iterator
// is crossed.
let log = [];
const t = (v) => (log.push(v), v);
function f(a, b) {
  return a ? (b ? "ab" : "a") : b ? "b" : void 0;
}
print(f(1, 1), f(1, 0), f(0, 1), f(0, 0));
function g(x) {
  return t(x) > 1 ? t("big") : t(x) < 0 ? t("neg") : (t("small"), x);
}
print(g(5), g(-1), g(0), log.join(","));
const h = (x) => (x ? void 0 : null);
const k = (x) => (x === 1 ? 10 : x === 2 ? 20 : x === 3 ? 30 : 0);
print(h(1), h(0), k(1), k(2), k(3), k(4));
function* gen(n) {
  yield n;
  return n > 1 ? "many" : "one";
}
print([...gen(2)], gen(1).next().value, JSON.stringify([gen(3).next(), ((it) => (it.next(), it.next()))(gen(3))]));
class A {
  constructor(o) {
    this.o = o;
  }
}
class B extends A {
  constructor(o, alt) {
    super(o);
    return alt ? { alt: true } : void 0;
  }
}
print(new B(1, false).o, new B(1, true).alt);
function fin(x) {
  try {
    return x ? t("try-a") : t("try-b");
  } finally {
    t("finally");
  }
}
log = [];
print(fin(1), fin(0), log.join(","));
function loop(xs) {
  for (const x of xs) {
    return x ? "first truthy" : "first falsy";
  }
  return "empty";
}
const it = {
  [Symbol.iterator]() {
    return { next: () => ({ value: 1, done: false }), return: () => (t("closed"), {}) };
  },
};
log = [];
print(loop([0]), loop([]), loop(it), log.join(","));
let v = 1;
function order() {
  return (v = 2) > 1 ? v : -v;
}
print(order(), v);
