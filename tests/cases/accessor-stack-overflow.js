// A recursion through inherited getters and setters that runs out of register stack: the
// RangeError comes where an accessor's frame would not fit, before its receiver and its argument
// are written above the caller's registers (no frame would release them: the stats executors
// would count them live). Started from frames of eight sizes, so that the frame that does not fit
// falls on each of the places it can.
class Chain {
  constructor(next) {
    this.next = next;
  }
  get depth() {
    const n = this.next;
    return n === null ? 0 : n.depth + 1;
  }
  set depth(v) {
    const n = this.next;
    if (n !== null) n.depth = v + 1;
  }
}
let chain = null;
for (let i = 0; i < 300000; i++) chain = new Chain(chain);
function go(write) {
  if (write) chain.depth = 0;
  return chain.depth;
}
function start0(k, write) {
  const r = go(write);
  return r;
}
function start1(k, write) {
  const a0 = k + 0;
  const r = go(write);
  return r + a0;
}
function start2(k, write) {
  const a0 = k + 0;
  const a1 = k + 1;
  const r = go(write);
  return r + a0 + a1;
}
function start3(k, write) {
  const a0 = k + 0;
  const a1 = k + 1;
  const a2 = k + 2;
  const r = go(write);
  return r + a0 + a1 + a2;
}
function start4(k, write) {
  const a0 = k + 0;
  const a1 = k + 1;
  const a2 = k + 2;
  const a3 = k + 3;
  const r = go(write);
  return r + a0 + a1 + a2 + a3;
}
function start5(k, write) {
  const a0 = k + 0;
  const a1 = k + 1;
  const a2 = k + 2;
  const a3 = k + 3;
  const a4 = k + 4;
  const r = go(write);
  return r + a0 + a1 + a2 + a3 + a4;
}
function start6(k, write) {
  const a0 = k + 0;
  const a1 = k + 1;
  const a2 = k + 2;
  const a3 = k + 3;
  const a4 = k + 4;
  const a5 = k + 5;
  const r = go(write);
  return r + a0 + a1 + a2 + a3 + a4 + a5;
}
function start7(k, write) {
  const a0 = k + 0;
  const a1 = k + 1;
  const a2 = k + 2;
  const a3 = k + 3;
  const a4 = k + 4;
  const a5 = k + 5;
  const a6 = k + 6;
  const r = go(write);
  return r + a0 + a1 + a2 + a3 + a4 + a5 + a6;
}
const starts = [start0, start1, start2, start3, start4, start5, start6, start7];
for (let k = 0; k < starts.length; k++) {
  for (const write of [false, true]) {
    try {
      starts[k](k, write);
      print(k, write, "no overflow");
    } catch (e) {
      print(k, write, e.name, e.message);
    }
  }
}
chain = null;
