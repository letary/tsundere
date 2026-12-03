// The errors the VM raises are objects of JS's kinds: checked through name, instanceof and the
// message where V8 has the same text. Reading a property of a number or a boolean is not an error.
function check(f) {
  try {
    f();
    return "no error";
  } catch (e) {
    return e.name + " " + (e instanceof Error) + " " + (e instanceof TypeError) + " " + e.message;
  }
}
let u;
const nul = null;
print(check(() => u.x));
print(check(() => nul.length));
print(check(() => u[0]));
print(check(() => nul["key"]));
print(check(() => {
  u.x = 1;
}));
print(check(() => {
  nul[3] = 1;
}));
print(check(() => {
  const n = 5;
  n.x = 1;
}));
print(check(() => {
  const n = 2.5;
  n[0] = 1;
}));
print(check(() => {
  const s = "abc";
  s.x = 1;
}));
print(check(() => {
  const s = "abc";
  s[0] = "z";
}));
print(check(() => {
  const s = "abc";
  s[5] = "z";
}));
print(check(() => {
  const s = "abc";
  s.length = 1;
}));
print(check(() => {
  const b = true;
  b.x = 1;
}));
const num = 5;
const flag = false;
print(num.foo, flag.bar, num["x"], (1.5).y);
// calling what is not a function (V8's message names the callee's expression, so only the kind)
const notFns = [undefined, null, 1, "s", {}, [1], true];
for (let i = 0; i < notFns.length; i++) {
  try {
    notFns[i]();
  } catch (e) {
    print(i, e.name, e instanceof TypeError, e instanceof RangeError);
  }
}
try {
  ({}).missing();
} catch (e) {
  print(e.name);
}
try {
  "str".method();
} catch (e) {
  print(e.name);
}
// new on what is not a constructor
try {
  new print();
} catch (e) {
  print(e.name);
}
try {
  const x = 1;
  new x();
} catch (e) {
  print(e.name);
}
// instanceof with a right side that is not a function, or has no prototype
print(check(() => 1 instanceof 5));
print(check(() => ({}) instanceof {}));
print(check(() => [] instanceof print));
print(check(() => 1 instanceof print));
print(check(() => "s" instanceof Error));
// a native function's error
const push = [].push;
print(check(() => push(1)));
