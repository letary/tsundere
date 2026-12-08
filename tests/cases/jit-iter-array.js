// The walk of an array in compiled code (`IterInit`, `IterNext` inline): what the interpreter's
// walk gives, whatever the array becomes during it.
function sum(a) { let s = 0; for (const x of a) s += x; return s; }
function names(a) { let s = ""; for (const o of a) s += o.n + ","; return s; }
function grow(a) { let n = 0; for (const x of a) { if (a.length < 8) a.push(x + 10); n += x; } return n + ":" + a.length; }
function shrink(a) { let s = ""; for (const x of a) { s += x; a.pop(); } return s + ":" + a.length; }
function clear(a) { let s = ""; for (const x of a) { s += x; a.length = 0; } return s; }
function holes(a) { let s = ""; for (const x of a) { s += x + ","; if (x === 1) delete a[2]; } return s; }
function early(a) { let s = 0; for (const x of a) { if (x > 2) break; s += x; } return s; }
function nested(a) { let s = 0; for (const x of a) for (const y of a) s += x * y; return s; }
function twice(a) { let s = 0; for (const x of a) s += x; for (const x of a) s += x; return s; }
function other(v) { let s = ""; for (const x of v) s += x; return s; }
function held() { const a = [{ n: "p" }, { n: "q" }]; let last; for (const o of a) { if (o) last = o; a[0] = null; a[1] = null; } return last.n; }
for (let k = 0; k < 4; k++) {
  console.log(sum([1, 2, 3, 4]), sum([]), sum([5]), sum([1.5, 2.5]));
  console.log(names([{ n: "a" }, { n: "b" }, { n: "c" }]));
  console.log(grow([1, 2, 3]), shrink([1, 2, 3, 4, 5]), clear([7, 8, 9]));
  console.log(holes([0, 1, 2, 3]), holes([, 1, , 3]));
  console.log(early([1, 2, 3, 4]), nested([1, 2, 3]), twice([1, 2, 3]));
  console.log(other("héllo"), other(new Set([1, 2, 3])), other(new Map([[1, 2]]).keys()), other((function* () { yield 4; yield 5; })()));
  console.log(held());
  try { other(undefined); } catch (e) { console.log(e instanceof TypeError); }
  try { other(5); } catch (e) { console.log(e instanceof TypeError); }
}
const saved = Array.prototype[Symbol.iterator];
Array.prototype[Symbol.iterator] = function* () { yield 100; yield 200; };
console.log(sum([1, 2, 3]), nested([1]));
Array.prototype[Symbol.iterator] = saved;
console.log(sum([1, 2, 3]));
class A extends Array {}
const sub = new A(); sub.push(4, 5);
console.log(sum(sub));
const own = [1, 2]; own[Symbol.iterator] = function* () { yield 9; };
console.log(sum(own));
