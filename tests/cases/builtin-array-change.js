// Array.prototype.push, pop and slice. push appends in order and returns the new length; pop
// removes the last element and returns it (undefined when empty); slice copies a range whose ends
// are ToIntegerOrInfinity, from the end when negative, clamped; an undefined end is the length.
const a = [];
print(a.push(1), a.push(2, 3), a.push(), a.length, a);
print(a.pop(), a.pop(), a, a.length, a.pop(), a.pop(), a.pop(), a.length);
const objs = [{ n: 1 }];
const popped = objs.pop();
print(popped.n, objs.length, objs.pop() === undefined);
const holder = [];
for (let i = 0; i < 10; i++) holder.push({ i: i }, [i]);
let total = 0;
while (holder.length > 0) {
  const x = holder.pop();
  total += x.length === undefined ? x.i : x[0];
}
print(total, holder.length, holder.push("again"), holder);
// push returns a number that behaves as an index
const idx = [];
const n = idx.push(5, 6, 7);
print(idx[n - 1], idx[n - 3], n === 3);
// slice
const s = [0, 1, 2, 3, 4];
print(s.slice(), s.slice(0), s.slice(2), s.slice(1, 3), s.slice(-2), s.slice(-3, -1), s.slice(2, -1));
print(s.slice(3, 1).length, s.slice(5).length, s.slice(10).length, s.slice(-10), s.slice(0, -10).length);
print(s.slice(1.7, 3.2), s.slice(-1.5), s.slice(0 / 0, 2), s.slice(1, 0 / 0).length, s.slice("1", "3"), s.slice(null, true));
print(s.slice(1 / 0).length, s.slice(-1 / 0, 1 / 0), s.slice(-0, 2), s.slice(2, undefined), s.slice(undefined, 2));
const copy = s.slice();
copy.push(5);
print(copy === s, s.length, copy.length, [].slice().length, [].slice(1, 2).length);
const nested = [{ k: 1 }, [2]];
const shallow = nested.slice();
print(shallow[0] === nested[0], shallow[1] === nested[1]);
// `this` undefined: V8's message for these three is the conversion's
const push = [].push;
const pop = [].pop;
const slice = [].slice;
const tries = [() => push(1), () => pop(), () => slice(0)];
for (let i = 0; i < tries.length; i++) {
  try {
    tries[i]();
  } catch (e) {
    print(i, e.name, e.message);
  }
}
// a method value is the same function everywhere
print([].push === a.push, [].slice === s.slice, typeof [].pop);
