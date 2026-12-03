// WeakRef while its target is alive: deref gives the same object; what is no target.
class Node {
  constructor(id) {
    this.id = id;
  }
}
const kept = new Node(1);
const ref = new WeakRef(kept);
print(typeof ref, ref instanceof WeakRef, ref.deref() === kept, ref.deref().id, Object.prototype.toString.call(ref));
const refs = [];
const strong = [];
for (let i = 0; i < 100; i++) {
  const n = new Node(i);
  strong.push(n);
  refs.push(new WeakRef(n), new WeakRef(n));
}
let sum = 0;
for (const r of refs) sum += r.deref().id;
print(sum, refs[5].deref() === refs[4].deref(), refs[5] === refs[4]);
const f = () => 1;
const arr = [1, 2];
print(new WeakRef(f).deref() === f, new WeakRef(arr).deref() === arr, new WeakRef(ref).deref() === ref);
for (const bad of [() => new WeakRef(1), () => new WeakRef("s"), () => new WeakRef(), () => WeakRef(kept), () => ref.deref.call({})]) {
  try {
    bad();
    print("no error");
  } catch (e) {
    print(e instanceof TypeError);
  }
}
