// hostcalls/set4-local.js with declared types.
function loop(n: i32): void {
  const set4 = api.set4;
  for (let i: i32 = 0; i < n; i++) set4(i, i * 0.5, 1.5, 2.5);
}

function main() {
  loop(10000000);
  return api.sum();
}
