// @engine: `gc()` and what it frees are this engine's (node has no `gc` without a flag, and
// collects on its own schedule).
// Private fields hold their values as properties do: an object that holds itself through one, a
// pair that hold each other, and a proxy whose own private field holds the proxy are cycles the
// collector frees once nothing else reaches them, and keeps while something does.
class Node {
  #next;
  #self = this;
  link(o) {
    this.#next = o;
    return this;
  }
}
class Returns {
  constructor(o) {
    return o;
  }
}
class Stamp extends Returns {
  #held;
  constructor(o, v) {
    super(o);
    this.#held = v;
  }
}
function probe(make) {
  const kept = make();
  const lost = new WeakRef(make());
  const held = new WeakRef(kept);
  gc();
  return [lost.deref() === undefined, held.deref() === kept];
}
console.log("self", ...probe(() => new Node()));
console.log("pair", ...probe(() => {
  const a = new Node();
  const b = new Node();
  a.link(b);
  b.link(a);
  return a;
}));
console.log("proxy", ...probe(() => {
  const p = new Proxy({}, {});
  new Stamp(p, p);
  return p;
}));
console.log("array", ...probe(() => {
  const a = [];
  new Stamp(a, a);
  return a;
}));
