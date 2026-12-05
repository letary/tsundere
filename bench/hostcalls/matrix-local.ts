// hostcalls/matrix-local.js with declared types.
function loop(n: i32, out: Float32Array): void {
  const getMatrix = api.getMatrix;
  for (let i: i32 = 0; i < n; i++) getMatrix(i, out);
}

function main() {
  const out: Float32Array = new Float32Array(16);
  loop(10000000, out);
  let s: f64 = 0;
  for (let k: i32 = 0; k < 16; k++) s += out[k];
  return s;
}
