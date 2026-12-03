// Functions whose bytecode is only a return of a parameter or of `this` (the JIT spike once
// compiled them): the result is a new reference, so the caller can drop it independently.
function id(x) { return x; }
function second(x, y) { return y; }
const holder = { me: function () { return this; }, v: 6 };
function test() {
  const keep = { v: 1 };
  id(keep);
  id(keep);
  id(keep);
  id(keep);
  const a = { v: 2 };
  const b = { v: 3 };
  print(keep.v, a.v, b.v);
  let r = id(keep);
  r = null;
  r = second(0, keep);
  r = null;
  const c = { v: 4 };
  print(keep.v, c.v, id(keep) === keep);
}
test();
let total = 0;
const shared = { v: 5 };
for (let i = 0; i < 1000; i++) {
  const o = id({ v: i });
  total += o.v + id(shared).v;
  second(o, shared);
}
print(total, shared.v);
let me = 0;
for (let i = 0; i < 100; i++) me += holder.me().v;
const kept = holder.me();
print(me, kept.v, kept === holder);
