// Reference counting under churn: many objects created and dropped, variables holding objects
// overwritten, nested structures released as a whole. The stats executor requires that nothing
// stays live at the end.
let keep = null;
let total = 0;
for (let i = 0; i < 100000; i++) {
  const o = { a: i, b: { c: i * 2 } };
  total += o.b.c - o.a;
  if (i % 1000 === 0) keep = o;
}
print(total, keep.a, keep.b.c);
// overwriting: the old value is released when the variable changes
let v = { n: 0 };
for (let i = 1; i <= 50000; i++) v = { n: v.n + 1, prev: null };
print(v.n);
// a chain that is dropped from its head (a long one: rc-long-chain-free.js)
let chain = null;
for (let i = 0; i < 1000; i++) chain = { next: chain, i: i };
let len = 0;
for (let n = chain; n !== null; n = n.next) len++;
chain = null;
print(len);
// objects stored into properties and elements and then replaced
const slots = { a: null, b: null };
const arr = [null, null, null];
for (let i = 0; i < 20000; i++) {
  slots.a = { i: i };
  slots.b = slots.a;
  arr[i % 3] = { i: i, inner: { j: i } };
}
print(slots.a.i, slots.b === slots.a, arr[0].inner.j, arr[1].i, arr[2].i);
// temporaries whose values are dropped right away
let sum = 0;
for (let i = 0; i < 10000; i++) {
  sum += { x: i }.x;
  sum += [i, i][1];
  sum += ({ y: { z: 1 } }).y.z;
}
print(sum);
