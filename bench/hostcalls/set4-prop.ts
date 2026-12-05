// hostcalls/set4-prop.js with declared types: the loop is compiled, the call is not typed.
function loop(n: i32): void {
  for (let i: i32 = 0; i < n; i++) api.set4(i, i * 0.5, 1.5, 2.5);
}

function main() {
  loop(10000000);
  return api.sum();
}
