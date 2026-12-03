// includes, lastIndexOf, at. includes compares with SameValueZero (NaN is found, -0 finds 0) and
// reads missing indices as undefined; lastIndexOf compares with === and skips them; positions go
// through ToIntegerOrInfinity and count from the end when negative. lastIndexOf's fromIndex is
// the last index when it is not passed, and 0 when it is passed as undefined.
const show = (v) => JSON.stringify(v);
function check(f) {
  try {
    return show(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
const nan = 0 / 0;
const inf = 1 / 0;
// includes
print([1, 2, 3].includes(2), [1, 2, 3].includes(4), [].includes(), [].includes(undefined), [1].includes(), [undefined].includes());
print([nan].includes(nan), [nan].indexOf(nan), [-0].includes(0), [0].includes(-0), [1 / 0].includes(inf), ["1"].includes(1), [1].includes("1"));
print([1, 2, 3].includes(3, -1), [1, 2, 3].includes(1, -1), [1, 2, 3].includes(1, -10), [1, 2, 3].includes(1, 3), [1, 2, 3].includes(3, inf), [1, 2, 3].includes(1, -inf));
print([1, 2, 3].includes(2, 1.9), [1, 2, 3].includes(2, "2"), [1, 2, 3].includes(1, nan), [1, 2, 3].includes(1, null), [1, 2, 3].includes(1, true));
const o = { k: 1 };
print([o].includes(o), [{ k: 1 }].includes({ k: 1 }), ["ab"].includes("a" + "b"), [null].includes(undefined), [false].includes(0));
const like = { length: 3, 0: "a", includes: [].includes, lastIndexOf: [].lastIndexOf, at: [].at };
print(like.includes(undefined), like.includes("a"), like.includes("a", 1), { length: 0, includes: [].includes }.includes(undefined));
// lastIndexOf
const a = [1, 2, 1, 2, 1];
print(a.lastIndexOf(1), a.lastIndexOf(2), a.lastIndexOf(3), a.lastIndexOf(1, 3), a.lastIndexOf(1, 2), a.lastIndexOf(2, 0));
print(a.lastIndexOf(1, -1), a.lastIndexOf(1, -2), a.lastIndexOf(1, -5), a.lastIndexOf(1, -6), a.lastIndexOf(1, inf), a.lastIndexOf(1, -inf));
print(a.lastIndexOf(1, undefined), a.lastIndexOf(2, undefined), a.lastIndexOf(), [undefined].lastIndexOf(), a.lastIndexOf(1, nan), a.lastIndexOf(1, 2.9));
print([nan].lastIndexOf(nan), [-0].lastIndexOf(0), [0].lastIndexOf(-0), [].lastIndexOf(1), [].lastIndexOf(undefined, -1), ["x"].lastIndexOf("x", 100));
print(like.lastIndexOf(undefined), like.lastIndexOf("a"), like.lastIndexOf("a", -3), like.lastIndexOf("a", -4));
// at
const b = [10, 20, 30];
print(b.at(0), b.at(2), b.at(3), b.at(-1), b.at(-3), b.at(-4), b.at(), b.at(1.7), b.at(-1.7), b.at("1"), b.at(nan), b.at(inf), b.at(-inf), b.at(null));
print([].at(0), [].at(-1), like.at(0), like.at(-1), like.at(-3));
// `this` undefined: these three do not name themselves
const fns = [[].includes, [].lastIndexOf, [].at];
for (let i = 0; i < fns.length; i++) {
  const f = fns[i];
  print(check(() => f(1)));
}
print([].includes.length, [].lastIndexOf.length, [].at.length);
