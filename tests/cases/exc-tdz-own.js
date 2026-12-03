// A `let` / `const` read or written by its own function before its declaration has run is a
// ReferenceError: at module level, in a function, in a block, through `typeof`, as the target of
// an assignment (after its right side ran) or an update, for a binding a closure captures, on
// every iteration of a loop, and in a copy of a `finally` block. Before the fix the read gave
// whatever the register held.
function show(e) {
  print(e.name + ": " + e.message);
}
try {
  print(early);
} catch (e) {
  show(e);
}
let early = 1;
print(early);
function g(a) {
  return a;
}
function f() {
  print(g(1.5) + 2.25);
  try {
    const s = later;
    print("not here", s);
  } catch (e) {
    show(e);
  }
  let later = "x";
  return later;
}
print(f());
function h() {
  const t = [1, 2, 3].length * 7;
  {
    try {
      print(y);
    } catch (e) {
      show(e);
    }
    let y = t;
    print(y);
  }
}
h();
function forms() {
  try {
    print(typeof z);
  } catch (e) {
    show(e);
  }
  try {
    z = 5;
  } catch (e) {
    show(e);
  }
  try {
    z++;
  } catch (e) {
    show(e);
  }
  try {
    z += 1;
  } catch (e) {
    show(e);
  }
  try {
    const v = v + 1;
    print("not here", v);
  } catch (e) {
    show(e);
  }
  let z = 0;
  print(typeof z, z);
}
forms();
function order() {
  let ran = false;
  const side = () => {
    ran = true;
    return 1;
  };
  try {
    w = side();
  } catch (e) {
    show(e);
  }
  print("right side ran:", ran);
  let w = 2;
  return w;
}
print(order());
function captured() {
  try {
    print(c);
  } catch (e) {
    show(e);
  }
  let c = "cell";
  const read = () => c;
  return read();
}
print(captured());
function shadowed() {
  const ReferenceError = "not the constructor";
  try {
    print(q);
  } catch (e) {
    print(e instanceof Error, e.name, ReferenceError);
  }
  let q = 1;
  return q;
}
print(shadowed());
function loop() {
  let n = 0;
  for (let i = 0; i < 2; i++) {
    try {
      n += v;
    } catch (e) {
      n += 10;
    }
    let v = i;
    n += v;
  }
  return n;
}
print(loop());
function fin() {
  try {
    try {
      return "returned";
    } finally {
      print(typeof after);
    }
  } catch (e) {
    show(e);
  }
  let after = 1;
  return "after " + after;
}
print(fin());
