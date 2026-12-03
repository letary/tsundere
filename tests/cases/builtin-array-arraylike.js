// The new Array.prototype methods on array-likes (an object with a length and index properties):
// they follow the spec's steps, reading `length` through ToLength and each index by name. The
// methods that would delete a property are in builtin-array-arraylike-delete.js.
const show = (v) => JSON.stringify(v);
function like(n, len) {
  const o = { length: len === undefined ? n : len };
  for (let i = 0; i < n; i++) o[i] = "v" + i;
  return o;
}
function attach(o) {
  o.concat = [].concat;
  o.includes = [].includes;
  o.at = [].at;
  o.reduce = [].reduce;
  o.some = [].some;
  o.flat = [].flat;
  o.splice = [].splice;
  o.unshift = [].unshift;
  o.fill = [].fill;
  o.copyWithin = [].copyWithin;
  o.reverse = [].reverse;
  o.sort = [].sort;
  o.toReversed = [].toReversed;
  o.toSorted = [].toSorted;
  o.toSpliced = [].toSpliced;
  o.with = [].with;
  o.lastIndexOf = [].lastIndexOf;
  return o;
}
const o = attach(like(3));
print(o.includes("v1"), o.at(-1), o.reduce((a, v) => a + v), o.some((v) => v === "v2"), o.lastIndexOf("v0"), show(o.flat()));
print(show(o.toReversed()), show(o.toSorted()), show(o.toSpliced(1, 1, "x")), show(o.with(0, "w")), o.length);
// the length goes through ToLength
print(attach(like(3, "2")).at(-1), attach(like(3, 1.9)).at(-1), attach(like(3, -5)).at(0), attach(like(3, 0 / 0)).includes("v0"), attach(like(2, true)).at(0));
print(show(attach(like(3, 2)).toReversed()), attach(like(0, 1e300)).lastIndexOf("x", 3), attach(like(2, null)).some(() => true));
// the writes land as properties, and the length is set at the end
const f = attach(like(3));
f.fill("z", 1);
print(f[0], f[1], f[2], f.length);
const r = attach(like(4));
r.reverse();
print(r[0], r[1], r[2], r[3]);
const s = attach({ length: 3, 0: "c", 1: "a", 2: "b" });
s.sort();
print(s[0], s[1], s[2]);
const cw = attach(like(5));
cw.copyWithin(0, 3);
print(cw[0], cw[1], cw[2], cw[3], cw[4]);
// splice that inserts as many as it removes moves nothing; one that grows moves up
const sp = attach(like(4));
print(show(sp.splice(1, 2, "a", "b")), sp[0], sp[1], sp[2], sp[3], sp.length);
const grow = attach(like(3));
print(show(grow.splice(1, 0, "new")), grow[0], grow[1], grow[2], grow[3], grow.length);
const u = attach(like(2));
print(u.unshift("a", "b"), u[0], u[1], u[2], u[3], u.length);
// an empty array-like gets its length set even when nothing moves
const e = attach({ length: "0" });
print(e.unshift(), typeof e.length, e.length, show(e.splice(0, 0)), e.length);
const noLength = attach({});
print(noLength.unshift(), noLength.length, show(noLength.toReversed()), noLength.includes(undefined));
// the methods that return `this` return the array-like itself
print(f.fill("q") === f, r.reverse() === r, s.sort() === s, cw.copyWithin(1, 2) === cw);
