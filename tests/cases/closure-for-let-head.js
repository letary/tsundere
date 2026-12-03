// Each iteration of `for (let i ...)` has its own i, copied from the previous one.
const fs = [];
for (let i = 0; i < 3; i++) fs.push(() => i);
print(fs[0](), fs[1](), fs[2]());
function inFunction() {
  const gs = [];
  for (let i = 0; i < 3; i++) {
    gs.push(() => i * 10);
    i += 0;
  }
  return gs[0]() + gs[1]() + gs[2]();
}
print(inFunction());
