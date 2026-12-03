// A `let` / `const` in a loop body is a fresh binding per iteration: closures created in
// different iterations do not share it. (The `for (let ...)` head variable: closure-for-let-head.)
function forBody() {
  const fs = [];
  for (let i = 0; i < 4; i++) {
    const j = i;
    let k = i * 10;
    fs.push(() => j + k);
    k++;
  }
  let r = 0;
  for (let i = 0; i < fs.length; i++) r = r * 100 + fs[i]();
  return r;
}
print(forBody());
function whileBody() {
  const fs = [];
  let i = 0;
  while (i < 3) {
    let v = i;
    fs.push(() => v);
    fs.push(() => {
      v += 100;
      return v;
    });
    i++;
  }
  return fs[0]() + fs[1]() * 1000 + fs[0]() + fs[2]() + fs[4]() + fs[5]() + fs[4]();
}
print(whileBody());
// nested loops: a binding per inner iteration, one per outer iteration
function nested() {
  const fs = [];
  for (let a = 0; a < 3; a++) {
    const outer = a;
    for (let b = 0; b < 2; b++) {
      const inner = b;
      fs.push(() => outer * 10 + inner);
    }
  }
  let r = 0;
  for (let i = 0; i < fs.length; i++) r += fs[i]() * (i + 1);
  return r;
}
print(nested());
// a binding in a plain block inside a loop, and a loop at module level
const mfs = [];
for (let i = 0; i < 3; i++) {
  {
    const x = i + 1;
    mfs.push(() => x);
  }
}
print(mfs[0](), mfs[1](), mfs[2]());
