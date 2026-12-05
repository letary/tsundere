// getMatrix(id, out) of the host: 16 floats copied into the program's Float32Array, the function
// read from the global object `api` at every call.
function loop(n, out) {
  for (let i = 0; i < n; i++) api.getMatrix(i, out);
}

function main() {
  const out = new Float32Array(16);
  loop(10000000, out);
  let s = 0;
  for (let k = 0; k < 16; k++) s += out[k];
  return s;
}
