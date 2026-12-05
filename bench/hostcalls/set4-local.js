// The host's set4 read from `api` once, into a local, and called through it.
function loop(n) {
  const set4 = api.set4;
  for (let i = 0; i < n; i++) set4(i, i * 0.5, 1.5, 2.5);
}

function main() {
  loop(10000000);
  return api.sum();
}
