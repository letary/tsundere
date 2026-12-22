// @engine: the text of a stack is this engine's (`at name (file:line:column)`, no message line), and so is when an object no register holds any more goes (at once: the counts)
// @jit: run inlines check, run inlines viaNative, hold inlines keep, boxes inlines watch, depth inlines hop
// Exceptions in the bodies of callees compiled into their callers (docs/jit.md, "Inlined
// callees"): thrown by a body's own instruction, by a call it makes, by a callee inlined in it;
// caught in the caller, with a `finally` there, two levels up, outside compiled code. Each stack
// names the callee's frame at the instruction that raised and the caller's at the call, as
// without inlining. Then a body that holds the last count of an object (its `this`, an
// argument, a temporary): the object goes when the call returns, as it does without inlining.
// Then a recursion through an inlined site to the stack's limit.
const frames = (e: unknown) =>
  String((e as Error).stack)
    .split("\n")
    .map((l) => l.trim().replace(/\(.*[\\/]/, "(").replace(/^at .*[\\/]/, "at "))
    .join(" | ");
const check = (x: f64) => {
  if (x === 5) {
    const o: any = null;
    return o.v as f64;
  }
  if (x === 7) throw new RangeError("seven");
  return x + 1;
};
const viaNative = (x: f64) => {
  if (x === 9) JSON.parse("{");
  return x;
};
let fin = 0;
function run(n: i32, f: (x: f64) => f64): f64 {
  let s: f64 = 0;
  try {
    for (let i: i32 = 0; i < n; i++) s += f(i);
  } finally {
    fin++;
  }
  return s;
}
function guarded(n: i32): string {
  try {
    return `${run(n, check)}`;
  } catch (e) {
    return `${(e as Error).name} ${frames(e)}`;
  }
}
for (let n: i32 = 3; n < 9; n++) print(guarded(n), fin);
for (let k = 0; k < 3; k++) print(run(4, check), run(4, viaNative), fin);
try {
  run(10, viaNative);
} catch (e) {
  print("outside", (e as Error).name, frames(e), fin);
}
try {
  run(8, check);
} catch (e) {
  print("outside", (e as Error).name, frames(e), fin);
}
// The last count of an object: a temporary of the body, its argument, its `this`.
let seen: WeakRef<object> | undefined;
const keep = (o: object) => {
  seen = new WeakRef(o);
  return 1;
};
function hold(n: i32): string {
  let out = "";
  for (let i: i32 = 0; i < n; i++) {
    keep({ i });
    out += seen!.deref() === undefined ? "gone " : "held ";
  }
  return out;
}
for (let k = 0; k < 3; k++) print(hold(3));
const box = () => ({
  v: 1,
  watch() {
    seen = new WeakRef(this);
    return this.v;
  },
});
function boxes(n: i32): string {
  let out = "";
  for (let i: i32 = 0; i < n; i++) {
    box().watch();
    out += seen!.deref() === undefined ? "gone " : "held ";
  }
  return out;
}
for (let k = 0; k < 3; k++) print(boxes(3));
// A recursion through an inlined site to the stack's limit, caught at its start, twice.
let hop: (n: i32) => i32 = (n: i32) => depth(n + 1);
let limit: i32 = 3;
function depth(n: i32): i32 {
  if (n > limit) return 0;
  return hop(n) + 1;
}
function deep(): string {
  try {
    return `${depth(0)}`;
  } catch (e) {
    return (e as Error).name;
  }
}
for (let n: i32 = 0; n < 4; n++) print(depth(n));
limit = 1 << 30;
print(deep(), deep());
