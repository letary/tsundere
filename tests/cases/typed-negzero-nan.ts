// -0 and NaN in typed code: f64 locals keep them, the unchecked comparisons get them right, -x of
// an i32 is a double (so -0 and 2^31 are possible).
function negOf(x: i32): f64 {
  return -x;
}
print(1 / negOf(0), negOf(5), negOf(-2147483648), negOf(2147483647));
function zeros(): f64 {
  const z: f64 = -0;
  const p: f64 = 0;
  let r: f64 = 0;
  if (z === p) r = r + 1;
  if (z < p) r = r + 10;
  if (1 / z < 0) r = r + 100;
  if (1 / (z + p) > 0) r = r + 1000;
  if (1 / (z * p) < 0) r = r + 10000;
  if (1 / (p - p) > 0) r = r + 100000;
  if (1 / -p < 0) r = r + 1000000;
  return r;
}
print(zeros());
function nans(): f64 {
  const n: f64 = 0 / 0;
  let r: f64 = 0;
  if (n === n) r = r + 1;
  if (n !== n) r = r + 10;
  if (n < 0 || n >= 0) r = r + 100;
  if (!(n < 0) && !(n >= 0)) r = r + 1000;
  let loops: i32 = 0;
  for (let x: f64 = n; x < 10; x = x + 1) loops = i32(loops + 1);
  return r + loops;
}
print(nans());
function nanArith(x: f64): f64 {
  const inf: f64 = 1 / 0;
  return x * inf - inf;
}
print(nanArith(1), nanArith(2) === nanArith(2), nanArith(0));
const nz: f64 = -0;
print(nz, 1 / nz, nz === 0, 1 / (nz * -1));
