// A postfix update of a member writes its value after the store, so the destination can be the
// object or the key being updated: `i = a[i]++` stores into the old `a[i]`, `o = o.x++` into the
// old `o`.
const a = [10, 20, 30];
function f() {
  let i = 0;
  i = a[i]++;
  print(i, a[0], a[1], a.length);
  let o = { x: 7 };
  o = o.x++;
  print(o);
  let p = { x: 1, y: 2 };
  const keep = p;
  p = p.y--;
  print(p, keep.y);
  let k = "x";
  const q = { x: 5 };
  k = q[k]++;
  print(k, q.x);
}
f();
