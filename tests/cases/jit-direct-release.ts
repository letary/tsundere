// @engine: the engine counts references, so an object is gone the moment its last strong reference is: an argument nothing else holds dies when the call that took it returns, where a collector keeps it
// @jit: probeTyped, holdTyped
// Arguments of direct calls are released when the callee returns, as the interpreter's call
// releases its window: an object passed to a function that keeps only a weak reference to it is gone
// right after the call, in a compiled caller as in an interpreted one; one the caller still holds
// lives on. The callee's result lives in the caller.
class Node {
  id: number;
  constructor(id: number) {
    this.id = id;
  }
}
let wr: WeakRef<Node> | null = null;
function holdTyped(o: Node, k: i32): i32 {
  wr = new WeakRef(o);
  return i32(k + 1);
}
function hold(o) {
  wr = new WeakRef(o);
  return o.id;
}
function make(id) {
  return new Node(id);
}
function probeTyped(n: i32): string {
  const out: string[] = [];
  const kept = new Node(-1);
  let acc: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    acc = acc * 0.5 + i * 0.25 - 1;
    const r = holdTyped(new Node(i), i);
    out.push(r + ":" + (wr!.deref() === undefined ? "gone" : "alive"));
    holdTyped(kept, i);
    out.push(wr!.deref() === kept ? "kept" : "lost");
  }
  return out.join(" ") + " " + acc;
}
print(probeTyped(3));
function probe(n: i32): string {
  const out: string[] = [];
  for (let i: i32 = 0; i < n; i++) {
    const r = hold(new Node(i));
    out.push(r + ":" + (wr!.deref() === undefined ? "gone" : "alive"));
    const m = make(i);
    hold(m);
    out.push(String(wr!.deref() === m));
  }
  return out.join(" ");
}
print(probe(3));
