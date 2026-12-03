// Closures over a local: independent instances, state shared between closures of one call,
// state that outlives the call, a module-level variable (a slot, not a cell).
function makeCounter(start) {
  let n = start;
  return () => ++n;
}
const c1 = makeCounter(0);
const c2 = makeCounter(100);
print(c1(), c1(), c2(), c1(), c2());
function makePair() {
  let v = 0;
  const inc = () => {
    v++;
    return v;
  };
  const get = () => v;
  const reset = (to) => {
    v = to;
  };
  return { inc: inc, get: get, reset: reset };
}
const p = makePair();
const q = makePair();
p.inc();
p.inc();
q.inc();
print(p.get(), q.get());
p.reset(50);
print(p.inc(), p.get(), q.get());
// the enclosing function writes after creating the closure; the closure sees it
function lateWrite() {
  let x = 1;
  const read = () => x;
  x = 2;
  const first = read();
  x += 40;
  return first * 100 + read();
}
print(lateWrite());
// a closure created before the declaration it captures runs
function lateDecl() {
  const f = () => later * 2;
  let later = 5;
  const first = f();
  later = 7;
  return first * 100 + f();
}
print(lateDecl());
// a closure that writes, read by the enclosing function afterwards
function writer() {
  let total = 0;
  const add = (k) => {
    total += k;
  };
  for (let i = 1; i <= 10; i++) add(i);
  return total;
}
print(writer());
let moduleCount = 0;
const bump = () => moduleCount++;
bump();
bump();
print(moduleCount, bump(), moduleCount);
// many counters alive at once
const counters = [];
for (let i = 0; i < 5; i++) counters.push(makeCounter(i * 10));
let s = 0;
for (let r = 0; r < 3; r++) for (let i = 0; i < counters.length; i++) s += counters[i]();
print(s);
