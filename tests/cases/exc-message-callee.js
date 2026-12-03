// @skip: a "not a function" / "not a constructor" message names the value ("5 is not a function"), not the callee expression as V8 does ("f is not a function"), all executors
// The message of calling something that is not a function names the expression.
const f = 5;
const o = { m: 1 };
try {
  f();
} catch (e) {
  print(e.message);
}
try {
  o.m();
} catch (e) {
  print(e.message);
}
try {
  o.missing();
} catch (e) {
  print(e.message);
}
try {
  new f();
} catch (e) {
  print(e.message);
}
