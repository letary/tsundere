// `&&=`, `||=`, `??=` on locals, captured variables, module bindings, members and computed
// members: the right side runs and the target is written only when the test lets it, the target's
// object and key are evaluated once, and the expression's value is the target's value after.
let a = 1;
let b = 0;
let c = null;
print((a &&= 2), (b &&= 3), (c &&= 4), a, b, c);
a = 0;
b = "x";
c = undefined;
print((a ||= "A"), (b ||= "B"), (c ||= "C"), a, b, c);
a = 0;
b = null;
c = false;
print((a ??= "A"), (b ??= "B"), (c ??= "C"), a, b, c);
let log = "";
function t(v) {
  log += v;
  return v;
}
let skip = 1;
skip ||= t("never");
skip = null;
skip &&= t("never");
skip = 0;
skip ??= t("never");
print(log === "", skip);
function local() {
  let x = null;
  let y = 5;
  x ??= 10;
  y ??= 20;
  let z = 0;
  const bump = () => {
    z ||= 7;
    return z;
  };
  return [x, y, bump(), z].join();
}
print(local());
// Members: the object and key once.
const o = { p: null, q: 1, list: [0, 2] };
let n = 0;
function key(k) {
  n++;
  return k;
}
o[key("p")] ??= "set";
o[key("q")] ??= "never";
o.list[key(0)] ||= "zero";
o.list[key(1)] &&= "two";
print(o.p, o.q, o.list.join(), n);
function getObj() {
  log += "obj";
  return o;
}
log = "";
getObj().missing ??= getObj().q;
print(o.missing, log);
// The value is the target's value after.
const box = { v: 0 };
print((box.v ||= 3), (box.v ||= 4), (box.v &&= 5), (box.v ??= 6));
