// The host's getMatrix read from `api` once, into a local.
function loop(n, out) {
  const getMatrix = api.getMatrix;
  for (let i = 0; i < n; i++) getMatrix(i, out);
}

function main() {
  const out = new Float32Array(16);
  loop(10000000, out);
  let s = 0;
  for (let k = 0; k < 16; k++) s += out[k];
  return s;
}
