// @jit: total inlines area, joined inlines add, mixed inlines area2
// Guesses that fail inside the bodies of callees compiled into their callers (docs/jit.md,
// "Inlined callees"): a typed field read of an object that is no instance of its declared class,
// a sum that meets a string. The body leaves its compiled code there, the interpreter finishes the
// callee and the caller goes on in its own code; the caller is compiled again without the guess
// (the callee's own code is not), once in the middle of a loop. Each result is the interpreter's.
class P {
  x: f64 = 0;
  y: f64 = 0;
  constructor(x: f64, y: f64) {
    this.x = x;
    this.y = y;
  }
}
const area = (p: P): f64 => p.x * p.y + 0.5;
function total(ps: P[], f: (p: P) => f64): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < ps.length; i++) s += f(ps[i]);
  return s;
}
const ps: P[] = [];
for (let i = 0; i < 10; i++) ps.push(new P(i, i + 1));
for (let r = 0; r < 3; r++) print(total(ps, area));
// Objects with the fields elsewhere: the guess of the body's field reads fails.
const others = [{ y: 2, x: 3 }, { x: 4, y: 5 }, new P(1, 1)] as unknown as P[];
for (let r = 0; r < 4; r++) print(total(others, area), total(ps, area));
// A sum compiled for numbers that meets strings.
const add = (a: any, b: any) => a + b;
function joined(xs: any[], f: (a: any, b: any) => any): string {
  let acc: any = 0;
  let n: i32 = 0;
  for (const x of xs) {
    acc = f(acc, x);
    n++;
  }
  return `${acc} ${n}`;
}
const nums = [1, 2, 3, 4];
for (let r = 0; r < 3; r++) print(joined(nums, add));
for (let r = 0; r < 3; r++) print(joined([1, "a", 2, "b"], add), joined(nums, add));
// The guess fails in the middle of a long loop: the caller is compiled again there, the loop goes
// on in the code it had, and its next call runs the new code.
const area2 = (p: P): f64 => p.x * p.y + 0.5;
function mixed(n: i32): f64 {
  let s: f64 = 0;
  const q = new P(2, 3);
  const o = { x: 2, y: 3 } as unknown as P;
  for (let i: i32 = 0; i < n; i++) s += area2(i < n / 2 ? q : o);
  return s;
}
for (let r = 0; r < 4; r++) print(mixed(r === 0 ? 1 : 3000));
