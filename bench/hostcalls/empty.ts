// hostcalls/empty.js with declared types.
function loop(n: i32): i32 {
  let s: i32 = 0;
  for (let i: i32 = 0; i < n; i++) s = i32(s + i);
  return s;
}

function main() {
  return loop(10000000);
}
