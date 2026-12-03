// @engine: the engine counts references, so a WeakRef's target is gone the moment its last strong reference is, where a collector keeps it until it runs
// A strong reference includes a register that last held the object and was not written since
// (a dead temporary of a frame that has not returned): the steps here run in functions of their
// own, whose frames are gone when the answer is read.
class Node {
  constructor(id) {
    this.id = id;
  }
}
function make(id) {
  return new WeakRef(new Node(id));
}
print(make(1).deref());

function twoRefs() {
  const held = new Node(2);
  const refs = [new WeakRef(held), new WeakRef(held)];
  print(refs[0].deref().id, refs[1].deref() === held);
  return refs;
}
const [a, b] = twoRefs();
print(a.deref(), b.deref());

// Many targets freed and their addresses reused: an emptied reference stays empty, a new one
// answers for the new object only.
const dead = [];
for (let i = 0; i < 2000; i++) dead.push(make(i));
const live = [];
const liveRefs = [];
function fill() {
  for (let i = 0; i < 2000; i++) {
    const n = new Node(i);
    live.push(n);
    liveRefs.push(new WeakRef(n));
  }
}
fill();
function count(refs) {
  let alive = 0;
  let sum = 0;
  for (const r of refs) {
    const t = r.deref();
    if (t !== undefined) {
      alive++;
      sum += t.id;
    }
  }
  return alive + ":" + sum;
}
print(count(dead), count(liveRefs));
live.length = 1000;
print(count(liveRefs));

// A WeakRef dropped before its target, and one that points to a WeakRef nothing else holds.
function dropped() {
  const t = new Node(9);
  new WeakRef(t);
  const chain = new WeakRef(new WeakRef(t));
  return t.id + ":" + chain.deref();
}
print(dropped());
