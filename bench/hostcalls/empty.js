// The loop of the host-call programs with no call in it: an int32 sum, so that no engine drops
// the loop. 10,000,000 iterations, as every program here.
function loop(n) {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + i) | 0;
  return s;
}

function main() {
  return loop(10000000);
}
