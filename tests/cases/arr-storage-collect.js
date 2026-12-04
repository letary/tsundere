// @engine: `gc()` and what it frees are this engine's (node has no `gc` without a flag).
// Cycles through arrays in each storage (object.rs, "Storage" at `Array`): elements in the
// array's own cell, in a block of the size classes, in a block of the system allocator. The
// collector names an array's elements wherever they are; what only a cycle holds dies, what the
// program reaches does not.
function probe(make) {
  const kept = make();
  const lost = new WeakRef(make());
  const held = new WeakRef(kept);
  gc();
  return [lost.deref() === undefined, held.deref() === kept];
}
function grown(n) {
  const a = [];
  for (let i = 0; i < n; i++) a.push({ i });
  a.push(a);
  return a;
}
console.log("in its cell", ...probe(() => { const a = [1, 2, null]; a[2] = a; return a; }));
console.log("holes in its cell", ...probe(() => { const a = new Array(6); a[3] = { a }; return a; }));
console.log("a block of the size classes", ...probe(() => grown(20)));
console.log("a block of the system", ...probe(() => grown(300)));
console.log("an object in a cell array", ...probe(() => { const o = {}; o.list = [o, o, o]; return o; }));
console.log("two arrays", ...probe(() => { const a = [0], b = [a]; a[0] = b; b.push(1, 2, 3, 4, 5, 6, 7); return a; }));
// What survives is whole, in every storage.
const keep = [grown(3), grown(30), grown(100), [1, 2, 3]];
gc();
let n = 0;
for (const a of keep) n += a.length;
gc();
console.log("kept", n, keep[1][29].i, keep[2][99].i, keep[1][30] === keep[1], keep[3].join(","));
