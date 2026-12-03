// @jit: capturedLater
// Compiled functions with captured variables: a typed loop runs compiled, then a block whose local
// a closure captures (its cell opcodes are exits); a closure that has its own typed loop and reads
// a captured variable after it; a captured parameter (its cell is made at entry).
function capturedLater(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s = s + i * 0.5;
  {
    let c: f64 = s;
    const twice = () => c * 2;
    s = f64(twice());
    c = 1;
    s = s + f64(twice());
  }
  return s;
}
print(capturedLater(0), capturedLater(1), capturedLater(10));
function withInner(n: i32): f64 {
  const scale: f64 = 0.5;
  let calls: i32 = 0;
  const g = (k) => {
    let s: f64 = 0;
    for (let i: i32 = 0; i < 4; i++) s = s + i;
    calls = i32(calls + 1);
    return s * scale + k;
  };
  let t: f64 = 0;
  for (let i: i32 = 0; i < n; i++) t = t + f64(g(i));
  return t + calls;
}
print(withInner(0), withInner(1), withInner(25));
function capturedParam(x: f64, n: i32): f64 {
  const get = () => x;
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    s = s + f64(get());
    x = x * 0.5;
  }
  return s;
}
print(capturedParam(8, 0), capturedParam(8, 1), capturedParam(8, 10));
