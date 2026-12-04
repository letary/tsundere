// Array storage (object.rs, "Storage" at `Array`): an array made with its length known keeps its
// elements in its own cell, one that grows moves them to a block of the size classes, then to one
// of the system allocator. Every way of making and changing an array, across each boundary: the
// cell's room (a literal of n has room for n rounded up to an even number), the largest cell
// (58 elements), the largest block of the size classes (63), and past them.
function show(name, a) {
  console.log(name, a.length, JSON.stringify(a));
}
function sum(a) {
  let s = 0;
  for (let i = 0; i < a.length; i++) s += a[i] === undefined ? 1000 : a[i];
  return s;
}

// Literals of each small size, each pushed past its room one element at a time.
const literals = [[], [1], [1, 2], [1, 2, 3], [1, 2, 3, 4], [1, 2, 3, 4, 5], [1, 2, 3, 4, 5, 6], [1, 2, 3, 4, 5, 6, 7]];
for (const a of literals) {
  const n = a.length;
  for (let k = 0; k < 6; k++) a.push(100 + k);
  console.log("literal", n, a.length, a.join(","), sum(a));
}

// Arrays the builtins make (their length known) and the spread, at sizes around each boundary.
for (const n of [0, 1, 2, 3, 4, 5, 15, 16, 17, 57, 58, 59, 62, 63, 64, 65, 127, 128, 129]) {
  const from = Array.from({ length: n }, (_, i) => i);
  const spread = [...from];
  const sliced = from.slice(0);
  const mapped = from.map((x) => x * 2);
  const holes = new Array(n);
  for (const a of [from, spread, sliced, mapped]) {
    a.push(-1, -2, -3);
    a.unshift(-4);
  }
  holes.push("end");
  console.log("made", n, from.length, sum(from), spread.length, sum(spread), sliced.length, sum(sliced), mapped.length, sum(mapped),
    holes.length, holes[n], holes[0], 0 in holes, n in holes);
}

// Holes: in the cell, then grown out of it, filled, deleted, and the length written.
const h = new Array(5);
show("holes", h);
h[1] = "a";
h[4] = "b";
show("filled", h);
delete h[1];
show("deleted", h);
h.length = 3;
show("shorter", h);
h.length = 6;
show("longer in its room", h);
h.length = 40;
console.log("longer out of its room", h.length, Object.keys(h).join(","));
h[45] = "far";
console.log("write past the end", h.length, Object.keys(h).join(","), h[44], h[45]);
h.length = 0;
show("emptied", h);
h.push(1, 2, 3);
show("again", h);

// The length written down and up around the room of a literal.
const w = [1, 2, 3];
w.length = 4;
show("w4", w);
w.length = 5;
show("w5", w);
w.length = 1;
w.push(9, 8, 7, 6, 5);
show("w after", w);

// The methods that move elements, on an array in its cell and on one grown out of it.
function moves(label, make) {
  const a = make();
  console.log(label, "splice", JSON.stringify(a.splice(1, 2, "x", "y", "z")), JSON.stringify(a));
  console.log(label, "shift", a.shift(), JSON.stringify(a));
  console.log(label, "unshift", a.unshift("p", "q"), JSON.stringify(a));
  console.log(label, "sort", JSON.stringify(a.sort()));
  console.log(label, "reverse", JSON.stringify(a.reverse()));
  console.log(label, "copyWithin", JSON.stringify(a.copyWithin(0, 3)));
  console.log(label, "fill", JSON.stringify(a.fill(0, 2, 4)));
  console.log(label, "pop", a.pop(), a.pop(), JSON.stringify(a));
  console.log(label, "splice all", JSON.stringify(a.splice(0)), JSON.stringify(a));
  a.push("after");
  console.log(label, "push after", JSON.stringify(a));
}
moves("cell", () => ["e", "d", "c", "b", "a"]);
moves("grown", () => {
  const a = ["e"];
  a.push("d", "c", "b", "a");
  return a;
});
moves("large", () => {
  const a = Array.from({ length: 70 }, (_, i) => "v" + String(i).padStart(2, "0"));
  return a;
});
const nums = [5, 3, 9, 1, 7, 2, 8];
nums.sort((x, y) => x - y);
nums.push(4, 6, 0);
nums.sort((x, y) => x - y);
show("sorted", nums);

// Closed arrays keep their storage as it is.
const fz = Object.freeze([1, 2, 3]);
try {
  fz.push(4);
} catch (e) {
  console.log("frozen push:", e.constructor.name);
}
show("frozen", fz);
const sealed = Object.seal(["a", "b", "c", "d"]);
sealed[0] = "z";
try {
  sealed.push("e");
} catch (e) {
  console.log("sealed push:", e.constructor.name);
}
show("sealed", sealed);
const shut = Object.preventExtensions([1]);
try {
  shut[1] = 2;
} catch (e) {
  console.log("not extensible:", e.constructor.name);
}
show("not extensible", shut);
const grownThenFrozen = [1];
grownThenFrozen.push(2, 3, 4, 5, 6);
Object.freeze(grownThenFrozen);
show("grown then frozen", grownThenFrozen);

// Objects in arrays: each element holds its count while it is in, in any storage.
class Box {
  constructor(v) {
    this.v = v;
  }
}
let boxes = [new Box(1), new Box(2), new Box(3)];
for (let i = 4; i <= 100; i++) {
  boxes.push(new Box(i));
  if (i % 10 === 0) boxes.splice(0, 3);
}
let total = 0;
for (const b of boxes) total += b.v;
console.log("boxes", boxes.length, total);
boxes = boxes.slice(10, 20);
console.log("sliced boxes", boxes.length, boxes[0].v, boxes[9].v);
const nested = [[1, [2, [3]]], [[4]]];
nested[0].push([5, 6]);
nested.push(nested[0]);
console.log("nested", JSON.stringify(nested));

// Named properties beside the elements, in any storage.
const named = [1, 2];
named.label = "two";
named.push(3, 4, 5, 6, 7);
named.other = { x: 1 };
console.log("named", named.length, named.label, named.other.x, Object.keys(named).join(","));

// Large arrays: made at once, and grown one element at a time past every block size.
const big = new Array(100000);
big[99999] = 1;
console.log("big holes", big.length, big[99999], big[5], 5 in big);
const grow = [];
for (let i = 0; i < 200000; i++) grow[i] = i;
let gs = 0;
for (let i = 0; i < grow.length; i += 1000) gs += grow[i];
console.log("grown", grow.length, gs, grow[199999]);
grow.length = 10;
console.log("cut", grow.length, grow.join(","));
const bigLit = Array.from({ length: 5000 }, (_, i) => i % 7);
console.log("from", bigLit.length, sum(bigLit), bigLit.slice(-3).join(","));
console.log("concat", [1, 2].concat([3], [4, 5, 6], 7).join(","), [].concat([]).length);
