// @engine: `gc()` and what it frees are this engine's (node has no `gc` without a flag, and
// collects on its own schedule).
// The cycle collector, seen through weak references: what is only held by a cycle dies at a
// collection, what the program still reaches does not, whatever cycles it is in.
function ring(n) {
  const first = { n: 0 };
  let last = first;
  for (let i = 1; i < n; i++) {
    last = last.next = { n: i, prev: last };
  }
  last.next = first;
  first.prev = last;
  return first;
}
function probe(make) {
  const kept = make();
  const lost = new WeakRef(make());
  const held = new WeakRef(kept);
  gc();
  return [lost.deref() === undefined, held.deref() === kept];
}
class Widget {
  constructor() {
    this.handlers = [() => this.clicks++, () => this];
    this.clicks = 0;
    this.self = this;
  }
}
console.log("ring", ...probe(() => ring(50)));
console.log("arrow that keeps this", ...probe(() => new Widget()));
console.log("map of itself", ...probe(() => { const m = new Map(); m.set("me", m).set(m, [m]); return m; }));
console.log("set", ...probe(() => { const s = new Set(); s.add({ s }); return s; }));
console.log("array", ...probe(() => { const a = [1, 2]; a.push(a, { a }); return a; }));
console.log("accessor", ...probe(() => { const o = {}; Object.defineProperty(o, "me", { get: () => o }); return o; }));
console.log("bound", ...probe(() => { const o = {}; o.f = function () { return this; }.bind(o, o); return o; }));
console.log("proxy", ...probe(() => { const t = {}; const p = new Proxy(t, {}); t.p = p; return p; }));
console.log("class and prototype", ...probe(() => { class K { static me = K; m() {} } K.prototype.k = new K(); return K; }));
console.log("promise", ...probe(() => { const p = new Promise(() => {}); p.then(() => p, () => p); return p; }));
console.log("generator", ...probe(() => { function* g() { const self = it; yield self; } const it = g(); it.next(); return it; }));
console.log("async frame", ...probe(() => { const o = {}; o.p = (async () => { await new Promise(() => {}); return o; })(); return o; }));
console.log("typed array", ...probe(() => { const t = new Float32Array(4); t.self = t; return t; }));
console.log("function with a property", ...probe(() => { const f = () => f; f.me = f; return f; }));
// What survives is whole: a collection in the middle of using it changes nothing.
const w = new Widget();
const r = ring(1000);
let sum = 0;
for (let p = r, i = 0; i < 2000; i++, p = p.next) {
  if (i % 500 === 0) gc();
  sum += p.n;
}
w.handlers[0]();
console.log(sum, w.clicks, w.handlers[1]() === w, r.prev.n, typeof gc());
// After a collection there is nothing left for the next one.
for (let i = 0; i < 100; i++) { const a = {}; const b = { a }; a.b = b; }
gc();
console.log(gc());
