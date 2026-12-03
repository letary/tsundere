// @engine: `gc()` and what it frees are this engine's (node has no `gc` without a flag, and
// collects on its own schedule).
// An iterator helper and an `Iterator.from` wrapper show the collector what they hold (the
// underlying iterator, its `next`, the callback, `flatMap`'s inner iterator): one that only a
// cycle through those keeps alive dies at a collection, one the program still reaches does not.
function probe(make) {
  const kept = make();
  const lost = new WeakRef(make());
  const held = new WeakRef(kept);
  gc();
  return [lost.deref() === undefined, held.deref() === kept].join();
}
function source(n) {
  let i = 0;
  return Object.setPrototypeOf({ next() { return { value: i, done: i++ >= n }; } }, Iterator.prototype);
}
// The callback holds the helper.
print(probe(() => {
  let h;
  h = [1, 2].values().map(() => h);
  return h;
}));
// The underlying iterator holds the helper.
print(probe(() => {
  const src = source(5);
  src.h = src.filter(() => true);
  return src.h;
}));
// Its `next` holds the helper.
print(probe(() => {
  const src = source(5);
  const h = src.take(2);
  src.next = function () { return { value: h, done: false }; };
  return src.drop(0);
}));
// flatMap's inner iterator, held while it is being flattened, holds the helper.
print(probe(() => {
  let h;
  h = source(3).flatMap(() => [h, h].values());
  h.next();
  return h;
}));
// The wrapper's iterator holds the wrapper.
print(probe(() => {
  const src = { next() { return { done: true }; } };
  src.w = Iterator.from(src);
  return src.w;
}));
// What is kept still works after the collection.
let h;
h = source(3).map((x) => [x, h === undefined]);
gc();
print(JSON.stringify(h.toArray()));
