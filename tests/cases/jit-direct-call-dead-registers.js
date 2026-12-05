// @env: TSUN_DERE_ALL=1
// A direct call between compiled functions builds the callee's frame above the caller's
// registers, where a dead register of an interpreted frame further out can still hold an object
// (the frame rules). The frame's slots must be released before they are written: else each call
// lost a count of what lay there, which then outlived the program (the stats executors' `0 live`;
// at the engine's drop the leaked objects' shapes were gone, and the final collection crashed).
const host = { sum4: (id, x, y, z) => id + x, mul: (a, b) => a * b, neg: (x) => -x };
const show = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name;
  }
};
const call4 = (f) => show(() => f(-1, 2.5, 0.25, 3));
function plus4(a, b, c, d) {
  return a + b + c + d;
}
call4(Math.max);
let acc = "";
for (let i = 0; i < 8; i++) acc += call4([host.sum4, host.mul, plus4, host.neg][i % 4]) + " ";
print(acc);
// More of the same shape: objects in the outer frame's temporaries, a chain of direct calls.
const inner = (o) => o.v + 1;
const middle = (o) => inner(o) * 2;
const outer = (o) => middle(o) + middle({ v: o.v });
let total = 0;
for (let i = 0; i < 50; i++) {
  const objs = [{ v: i }, { v: -i }, { w: [i] }];
  total += outer(objs[i % 2]) + objs[2].w.length;
}
print(total);
