// splice, shift, unshift on arrays. splice(start, deleteCount, ...items): no argument removes
// nothing, a start alone removes the rest, an undefined count is 0, counts and positions go
// through ToIntegerOrInfinity and are clamped; it returns the removed elements. shift removes the
// first element, unshift puts the items in front and returns the new length. (On array-likes:
// builtin-array-arraylike.js.)
const show = (v) => JSON.stringify(v);
function check(f) {
  try {
    return show(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
const inf = 1 / 0;
function sp(args) {
  const a = [1, 2, 3, 4, 5];
  let r;
  if (args.length === 0) r = a.splice();
  else if (args.length === 1) r = a.splice(args[0]);
  else if (args.length === 2) r = a.splice(args[0], args[1]);
  else if (args.length === 3) r = a.splice(args[0], args[1], args[2]);
  else r = a.splice(args[0], args[1], args[2], args[3]);
  return show(r) + "|" + show(a);
}
// every combination of missing arguments
print(sp([]), sp([undefined]), sp([2]), sp([-2]), sp([10]), sp([-10]));
print(sp([1, undefined]), sp([1, 0]), sp([1, 2]), sp([1, 10]), sp([1, -1]), sp([1, inf]), sp([1, 0 / 0]));
print(sp([0 / 0, 1]), sp([inf, 1]), sp([-inf, 1]), sp([1.7, 1.7]), sp(["1", "2"]), sp([null, true]));
// insert, replace, grow, shrink
print(sp([1, 0, "a"]), sp([1, 0, "a", "b"]), sp([1, 2, "a"]), sp([1, 1, "a", "b"]), sp([4, 1, "a", "b"]), sp([5, 0, "a", "b"]));
print(sp([0, 5, "a"]), sp([-1, 1, "z"]), sp([0, 0, "a", "b"]), sp([3, 2, "a", "b"]), sp([2, 3]));
const objs = [{ n: 1 }, { n: 2 }, { n: 3 }];
const removed = objs.splice(1, 1);
print(removed[0].n, objs.length, objs[1].n, show([].splice(0, 1)), show([].splice(0, 0, "x")));
// a big shift of elements
const big = [];
for (let i = 0; i < 100; i++) big.push(i);
const mid = big.splice(10, 80, "x");
print(mid.length, mid[0], mid[79], big.length, show(big.slice(8, 13)));
big.splice(1, 0, "a", "b", "c");
print(big.length, show(big.slice(0, 6)), big[big.length - 1]);
// shift and unshift
const q = [1, 2, 3];
print(q.shift(), show(q), q.shift(), q.shift(), show(q), q.shift(), q.length, [].shift());
const u = [3];
print(u.unshift(1, 2), show(u), u.unshift(), show(u), u.unshift(0), show(u), [].unshift("x"), [].unshift());
const queue = [];
for (let i = 0; i < 10; i++) queue.push(i);
let drained = "";
while (queue.length > 0) drained += queue.shift();
print(drained, queue.length);
const stack = [];
for (let i = 0; i < 5; i++) stack.unshift({ i: i });
print(show(stack), stack[0].i);
// `this` undefined
const fns = [[].splice, [].shift, [].unshift];
for (let i = 0; i < fns.length; i++) {
  const f = fns[i];
  print(check(() => f(0)));
}
print([].splice.length, [].shift.length, [].unshift.length, [].splice.name);
