// In `target = value` the target's object and key are evaluated before the value, so an
// assignment inside the value cannot redirect the write.
function elems() {
  const arr = [10, 20];
  let i = 0;
  arr[i] = i++;
  print(arr[0], arr[1], arr.length, i);
  const a = [1, 2, 3];
  let j = 0;
  a[j] += j++;
  print(a[0], a[1], j);
  let k = 0;
  a[k] = (k = 2);
  print(a[0], a[2], k);
}
elems();
function props() {
  const a = { v: 1 };
  const b = { v: 2, w: 9 };
  let o = a;
  o.v = (o = b).w;
  print(a.v, b.v);
  o = a;
  o.v += (o = b).w;
  print(a.v, b.v);
}
props();
// the same at module level and through a captured variable
const m = [5, 6];
let mi = 0;
m[mi] = mi++;
print(m[0], m[1], mi);
function captured() {
  const arr = [7, 8];
  let i = 0;
  const bump = () => i++;
  arr[i] = bump();
  print(arr[0], arr[1], i);
}
captured();
