// @engine: the text of a stack is this engine's (`at name (file:line:column)`, no message line), and so is the depth a recursion reaches
// @jit: level1, level2, typedThrow, guarded, deepTyped, mutualA, mutualB
// Exceptions through direct calls (a compiled caller entering its compiled callee itself): thrown
// by a callee's instruction, by a call it makes through the VM, by a typed function, caught in the
// caller, two levels up, outside compiled code, in a callee's own handler; each stack names every
// frame at the instruction that raised or called, as the interpreter's does. Then recursions
// through direct calls to the stack's limit: a typed function calling itself, two calling each
// other, each caught at the bottom and the stack usable again.
const frames = (e) =>
  String(e.stack)
    .split("\n")
    .map((l) => l.trim().replace(/\(.*[\\/]/, "(").replace(/^at .*[\\/]/, "at "));
function thrower(x: f64): f64 {
  if (x === 5) {
    const o: any = null;
    return f64(o.v);
  }
  return x + 1;
}
function viaNative(x: f64): f64 {
  if (x === 4) JSON.parse("{");
  return x;
}
function typedThrow(x: f64): f64 {
  if (x === 3) throw new RangeError("three");
  return thrower(x) + viaNative(x);
}
function level2(from: i32, n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = from; i < n; i++) s = s + typedThrow(f64(i));
  return s;
}
function level1(from: i32, n: i32): f64 {
  try {
    return level2(from, n);
  } catch (e) {
    print("level1 caught", (e as Error).name, frames(e).join(" | "));
    return -1;
  }
}
print(level1(0, 3), level1(3, 4), level1(4, 5), level1(5, 6));
try {
  level2(0, 6);
} catch (e) {
  print("outside", (e as Error).name, frames(e).join(" | "));
}
// A callee that catches its own exception, called directly in a loop.
function guarded(x: f64): f64 {
  try {
    return typedThrow(x);
  } catch (e) {
    return -x;
  }
}
function sumGuarded(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s = s + guarded(f64(i));
  return s;
}
print(sumGuarded(6));
// To the stack's limit: a RangeError at the bottom, caught where the recursion started, and again.
function deepTyped(n: i32): i32 {
  return i32(deepTyped(i32(n + 1)) + 1);
}
function catchDeep(): string {
  try {
    deepTyped(0);
    return "no error";
  } catch (e) {
    return (e as Error).name + " " + (e as Error).message;
  }
}
print(catchDeep(), catchDeep());
let depth = 0;
function mutualA(n: i32): i32 {
  depth = n;
  return i32(mutualB(i32(n + 1)) + 1);
}
function mutualB(n: i32): i32 {
  return i32(mutualA(i32(n + 1)) + 1);
}
try {
  mutualA(0);
} catch (e) {
  print((e as Error).name, depth > 1000);
}
// Untyped callees (compiled by the jit-all executors) to the limit, with a handler at every level.
function down(n) {
  try {
    return down(n + 1);
  } catch (e) {
    return n;
  }
}
print(down(0) > 1000, down(0) > 1000);
print(level1(0, 2), sumGuarded(3));
