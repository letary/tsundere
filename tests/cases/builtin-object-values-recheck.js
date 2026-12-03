// Object.values, Object.entries and Object.assign ask each key again before they read it: a
// getter that deletes a later key or makes it non-enumerable is seen.
const o = {
  get a() { delete this.c; Object.defineProperty(this, "b", { enumerable: false }); return 1; },
  b: 2,
  c: 3,
  d: 4,
};
console.log(JSON.stringify(Object.values(o)));
const p = { get a() { delete this.b; return 1; }, b: 2, c: 3 };
console.log(JSON.stringify(Object.entries(p)));
const q = { get a() { Object.defineProperty(this, "b", { enumerable: false }); return 1; }, b: 2, [Symbol.for("s")]: 5 };
const t = Object.assign({}, q);
console.log(Object.keys(t).join(), t[Symbol.for("s")]);
const arr = [1, 2];
console.log(JSON.stringify(Object.entries(arr)), JSON.stringify(Object.values("ab")));
function f() {}
f.x = 1;
console.log(JSON.stringify(Object.entries(f)));
