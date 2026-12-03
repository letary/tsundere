// `this` in arrow functions: the enclosing function's, through nested arrows, kept by a closure
// that outlives the call; `this` at module level is undefined.
const o = {
  v: 1,
  nested() {
    const a = () => () => () => this.v;
    return a()()();
  },
  later() {
    return () => this.v * 10;
  },
  inner() {
    // a function expression has its own `this`; an arrow inside it sees that one
    return function () {
      return (() => this)();
    };
  },
};
const later = o.later();
o.v = 2;
print(o.nested(), later(), o.inner()() === undefined, o.inner().call(o) === o);

// `this` at module level, and in an arrow at module level
const top = () => this;
print(this === undefined, top() === undefined);

// an arrow in a loop in a method captures the same `this` each iteration
const sum = {
  base: 100,
  total(xs) {
    const fs = [];
    for (let i = 0; i < xs.length; i++) fs.push(() => this.base + xs[i]);
    let t = 0;
    for (let i = 0; i < fs.length; i++) t += fs[i]();
    return t;
  },
};
print(sum.total([1, 2, 3]));
