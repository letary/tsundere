// set4(id, x, y, z) of the host (docs/benchmarks.md, "Calls of host functions") read from the
// global object `api` at every call: the old way a host's functions are reached.
function loop(n) {
  for (let i = 0; i < n; i++) api.set4(i, i * 0.5, 1.5, 2.5);
}

function main() {
  loop(10000000);
  return api.sum();
}
