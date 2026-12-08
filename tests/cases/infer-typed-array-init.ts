// A variable that starts with `new Float32Array(n)` (or any typed array made by its class's
// name) is predicted one with no declaration, a `const` and a `let` alike, at the module's level
// and in a function: its elements are read as numbers in typed code. A prediction only: the
// variable may be given anything later, and a name of the program's own that hides the class is
// no typed array.
const scratch = new Float32Array(4);
let other = new Int32Array(3);
scratch[0] = 1.5;
scratch[1] = 2.5;
scratch[2] = 3.5;
other[0] = 7;
other[1] = -8;
function sum(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    s += scratch[0] + scratch[1] * 2 + scratch[2] + scratch[3] + other[0] + other[1];
  }
  return s;
}
function local(n: i32): f64 {
  const a = new Float64Array(3);
  let b = new Uint8Array(2);
  a[0] = 0.25;
  a[2] = n;
  b[1] = 300;
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s += a[0] + a[1] + a[2] + b[0] + b[1];
  return s;
}
console.log(sum(3), local(4));
// Past the end: undefined, a NaN in the sum, as untyped.
function past(): f64 {
  const a = new Float32Array(2);
  const x: f64 = f64(a[5]);
  return x;
}
console.log(past());
// The variable given another value afterwards: the reads go on as written.
other = [10, 20, 30] as any;
console.log(sum(1));
// A class of the program's under the name.
function shadow(): number {
  class Float32Array {
    0 = "a";
    1 = "b";
    constructor(_n: number) {}
  }
  const v = new Float32Array(2) as any;
  return v[0] + v[1];
}
console.log(shadow());
