// Objects holding objects: chains, aliasing (one inner object in two places), replacement.
const shared = { n: 1 };
const a = { inner: shared, tag: 1 };
const b = { tag: 2, inner: shared };
a.inner.n = 5;
print(b.inner.n, a.inner === b.inner);
b.inner = { n: 9 };
print(a.inner.n, b.inner.n, shared.n);
const deep = { l1: { l2: { l3: { l4: { v: 42 } } } } };
print(deep.l1.l2.l3.l4.v);
deep.l1.l2.l3.l4.v++;
deep.l1.l2 = { l3: { l4: { v: deep.l1.l2.l3.l4.v * 2 } } };
print(deep.l1.l2.l3.l4.v);
// a linked list built and walked
let list = null;
for (let i = 1; i <= 10; i++) list = { v: i, next: list };
let sum = 0;
let len = 0;
for (let n = list; n !== null; n = n.next) {
  sum += n.v;
  len++;
}
print(sum, len, list.v, list.next.next.v);
// reverse it in place
let prev = null;
let cur = list;
while (cur !== null) {
  const next = cur.next;
  cur.next = prev;
  prev = cur;
  cur = next;
}
print(prev.v, prev.next.v, prev.next.next.next.v);
// objects as values in an object literal built from variables (shorthand)
const x = { v: 1 };
const y = { v: 2 };
const pair = { x, y, sum: x.v + y.v };
print(pair.x.v, pair.y.v, pair.sum, pair.x === x);
// vectors as small objects
function vadd(p, q) { return { x: p.x + q.x, y: p.y + q.y, z: p.z + q.z }; }
function vscale(p, k) { return { x: p.x * k, y: p.y * k, z: p.z * k }; }
let v = { x: 0, y: 0, z: 0 };
for (let i = 0; i < 10; i++) v = vadd(v, vscale({ x: 1, y: 2, z: 3 }, i));
print(v.x, v.y, v.z);
