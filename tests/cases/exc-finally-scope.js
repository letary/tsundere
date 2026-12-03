// A copy of a `finally` block inlined at a `return`, `break` or `continue` is compiled as if it
// stood where it is written: it sees the bindings the block sees, not the ones in scope at the
// jump, and its own `break` / `continue` leave the loops around the `try`.
function f() {
  let x = "outer";
  try {
    let x = "inner";
    return x;
  } finally {
    print(x);
  }
}
print(f());
function g() {
  const out = [];
  for (let i = 0; i < 3; i++) {
    let x = "loop " + i;
    try {
      let x = "block " + i;
      if (i === 1) continue;
      if (i === 2) break;
      out.push(x);
    } finally {
      out.push(x);
    }
  }
  return out.join(", ");
}
print(g());
// A captured binding of the same name between the try and the jump.
function h() {
  let v = 1;
  try {
    {
      let v = 2;
      const get = () => v;
      if (get() === 2) return "returned";
    }
  } finally {
    print("finally sees", v);
  }
}
print(h());
// The copy at the `return` of an inner loop: its `continue` and `break` are the outer loop's.
function k() {
  let log = "";
  for (let i = 0; i < 3; i++) {
    try {
      for (let j = 0; j < 3; j++) {
        if (j === 1) return "never";
        log += j;
      }
    } finally {
      log += "f";
      if (i === 1) break;
      continue;
    }
  }
  return log;
}
print(k());
