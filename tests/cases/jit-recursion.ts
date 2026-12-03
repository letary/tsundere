// @jit: down, fa, evenSum, oddSum
// Recursion between compiled and interpreted functions: a compiled function leaves at a call into
// an untyped one, which calls the compiled one again; every activation enters compiled code anew
// and the interpreter continues each one where it left.
function down(n: i32, trail: number[]): i32 {
  let s: i32 = 0;
  for (let i: i32 = 0; i < n; i++) s = i32(s + i);
  if (n <= 0) return s;
  return i32(s + i32(bounce(n, trail)));
}
function bounce(n, trail) {
  trail.push(n);
  return down(i32(n - 1), trail) * 2;
}
const trail: number[] = [];
print(down(0, trail), down(10, trail), trail.length, trail[0], trail[9]);
function fa(n: i32): f64 {
  let x: f64 = n * 0.5;
  for (let i: i32 = 0; i < 3; i++) x = x + i;
  if (n <= 0) return x;
  return x + f64(fb(n));
}
function fb(n) {
  return fa(i32(n - 1)) / 2;
}
print(fa(0), fa(1), fa(30), fa(2000));
// a typed function calling a typed function (both compiled, the call is an exit)
function evenSum(n: i32): f64 {
  if (n <= 0) return 0;
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s = s + (i & 1);
  return s + oddSum(i32(n - 1));
}
function oddSum(n: i32): f64 {
  if (n <= 0) return 1;
  return n * 0.25 + evenSum(i32(n - 1));
}
print(evenSum(1), evenSum(10), oddSum(301));
