// An arrow function sees the `this` of the function it is written in.
const o = {
  v: 5,
  get: function () {
    const f = () => this.v;
    return f();
  },
  later: function () { return () => this.v; },
};
print(o.get(), o.later()());
