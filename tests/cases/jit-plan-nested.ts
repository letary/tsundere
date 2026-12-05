// @jit: enough, loop
// The planner's rule for calls of functions that stay interpreted (`plan::interpreted_calls`): a
// function whose typed work is worth less than its nested runs of the interpreter stays
// interpreted (`one`), one whose work is worth more is compiled (`enough`); the hint is the module
// slot's value when the function is compiled, and the slot may hold another function later (a
// typed one, then an untyped one again): every way gives the same results.
let cx = (v: any): number => v.x ?? v[0];
const cy = (v: any): number => v.y ?? v[1];
function one(v: any): number {
  const x: f64 = f64(cx(v));
  return x;
}
function enough(v: any): number {
  const x: f64 = f64(cx(v)), y: f64 = f64(cy(v));
  const s: f64 = x * x + y * y;
  const t: f64 = s * s * 0.25 + x * 3 - y / 2 + s * 1.5;
  return t * 0.5 + x - y;
}
function loop(vs: any[], n: i32): number {
  let t = 0;
  for (let r: i32 = 0; r < n; r++) for (let i: i32 = 0; i < vs.length; i++) t += one(vs[i]) + enough(vs[i]);
  return t;
}
const vs: any[] = [{ x: 1, y: 2 }, [3, 4], { x: 5, y: 0.5 }, [6, -1]];
print(loop(vs, 3));
cx = (v: any): number => {
  const k: f64 = f64(v.x ?? v[0]);
  return k * 2;
};
print(loop(vs, 3));
cx = (v: any): number => -(v.x ?? v[0] ?? 0);
print(loop(vs, 3), one({ x: 9 }), enough([1, 1]));
