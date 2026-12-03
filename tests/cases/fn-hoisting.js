// Function declarations are hoisted to the top of their block: callable before their text, from
// each other, and a declaration in a loop body is a fresh closure per iteration.
print(later(2), twice(later(1)));
function later(x) { return x * 100; }
function twice(x) { return x * 2; }
function outer(n) {
  const r = inner(n) + helper();
  function inner(k) { return k + helper(); }
  function helper() { return n * 1000; }
  return r;
}
print(outer(1), outer(2));
// (nested declarations that call each other make a cycle: fn-recursive-closures.js)
// a declaration in a block and in a loop body
function blocks() {
  let total = 0;
  {
    function inBlock() { return 5; }
    total += inBlock();
  }
  const fs = [];
  for (let i = 0; i < 3; i++) {
    const k = i * 10;
    function perIteration() { return k; }
    fs.push(perIteration);
  }
  return total * 1000 + fs[0]() + fs[1]() * 2 + fs[2]() * 3;
}
print(blocks());
// a function that reads a module variable declared after it, and one that sets it
function readLate() { return lateValue; }
function setLate(v) { lateValue = v; }
let lateValue = 7;
print(readLate());
setLate(9);
print(readLate(), lateValue);
