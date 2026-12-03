// Async generators: a request's promise is resolved with its iterator result as any promise is
// with an object, so a `then` the result inherits is looked up (and here, not a function).

const out = (...xs) => console.log(...xs);
Object.defineProperty(Object.prototype, "then", {
  configurable: true,
  get() {
    if (Object.getOwnPropertyNames(this).join() === "value,done") out("then read on a result:", this.value, this.done);
    return undefined;
  },
});
async function* plain() {
  yield "v";
  return "r";
}
const pl = plain();
pl.next().then((r) => out("plain 1", r.value, r.done));
pl.next().then((r) => out("plain 2", r.value, r.done));
pl.next().then((r) => {
  out("plain 3", r.value, r.done);
  delete Object.prototype.then;
});
