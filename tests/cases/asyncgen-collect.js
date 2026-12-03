// @engine: `gc()` and what it frees are this engine's (node has no `gc` without a flag).
// The cycle collector and async generators: a suspended one held only by the promise it waits
// for (and that promise only by it), one that holds itself in a variable, one with requests
// queued, the async-from-sync wrapper in a `for await` that never finishes: each is freed once
// nothing else reaches it, and what the program still reaches is not. The jobs are let run
// before each collection: a job waiting in the queue holds what it will resume.
async function probe(make) {
  const kept = make();
  const lost = new WeakRef(make());
  const held = new WeakRef(kept);
  for (let i = 0; i < 10; i++) await null;
  gc();
  return [lost.deref() === undefined, held.deref() === kept];
}
const never = () => new Promise(() => {});
const cases = [
  ["awaiting forever", () => {
    async function* g() {
      await never();
    }
    const it = g();
    it.next();
    return it;
  }],
  ["holds itself", () => {
    async function* g() {
      const self = it;
      yield self;
      await never();
    }
    const it = g();
    it.next();
    it.next();
    return it;
  }],
  ["requests queued", () => {
    async function* g() {
      await never();
      yield 1;
    }
    const it = g();
    for (let i = 0; i < 5; i++) it.next(it);
    it.return(it);
    return it;
  }],
  ["for await over a sync iterator", () => {
    const o = {};
    o.p = (async () => {
      for await (const v of [never(), o]) o.v = v;
    })();
    return o;
  }],
  ["yield* to itself", () => {
    const o = {};
    async function* g() {
      yield* o.it;
    }
    o.it = g();
    o.it.next();
    return o;
  }],
  ["suspended at a yield", () => {
    async function* g() {
      const self = it;
      yield 1;
    }
    const it = g();
    it.next();
    return it;
  }],
  ["never started", () => {
    async function* g() {
      const self = it;
    }
    const it = g();
    return it;
  }],
];
(async () => {
  for (const [name, make] of cases) console.log(name, ...(await probe(make)));
  // What the probes kept is garbage now: one collection takes all of it.
  for (let i = 0; i < 10; i++) await null;
  gc();
  console.log(gc());
})();
