// The object of a member read is evaluated before its key: an assignment in the key does not
// change the object already read.
function f() {
  let a = [5, 6];
  const b = [0, 1];
  print(a[(a = b)[0]]);
  print(a[0], a === b);
  let o = { k: "o", p: "from the old o" };
  const p = { k: "p", p: "from p" };
  print(o[(o = p).k]);
  print(o.k);
}
f();
