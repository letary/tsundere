// Recursion through native functions ends in JS's stack-overflow RangeError, which a handler
// catches: the interpreter runs nested on the native stack once per native that calls back, and
// the VM bounds that nesting. The depth reached is not printed (node's limit differs). The frames
// on the way out are released and the VM goes on; a JS recursion that overflows the register
// stack inside a callback is the same RangeError, caught outside the native.
let levels = 0;
function through(n) {
  levels++;
  return [n].map((x) => through(x + 1))[0];
}
try {
  through(0);
} catch (e) {
  print(e.name, e instanceof RangeError, e.message, levels > 100);
}
print([1, 2, 3].map((x) => x * 2));
// a handler at every level: the innermost takes it, the levels above go on normally
let deepest = 0;
function guarded(n) {
  try {
    return [n].map((x) => guarded(x + 1))[0];
  } catch (e) {
    deepest = n;
    return n;
  }
}
const r = guarded(0);
print(r === deepest, r > 100);
// a JS recursion inside a callback
function down(n) {
  return down(n + 1) + 1;
}
try {
  [1].forEach(() => down(0));
} catch (e) {
  print(e.name, e.message);
}
// alternating JS and native levels, objects held at each
function mixed(n, held) {
  if (n % 2 === 0) return mixed(n + 1, { prev: held, n: n });
  return [held].map((h) => mixed(n + 1, h))[0];
}
try {
  mixed(0, null);
} catch (e) {
  print(e.name);
}
// many deep overflows in a row: nothing accumulates
let overflows = 0;
for (let i = 0; i < 20; i++) {
  try {
    through(0);
  } catch (e) {
    overflows++;
  }
}
print(overflows, [5].map(Math.sqrt)[0]);
