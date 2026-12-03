// @uncaught: Uncaught Error: from the callback
// An exception that no handler catches, thrown in a callback inside native frames that hold
// values: it passes through all of them, and they release what they hold (the stats executors
// require `0 live`).
const held = [{ a: 1 }, { b: 2 }];
held.map((o) =>
  [o, [o]].map((p) => {
    if (p.b) throw new Error("from the callback");
    return { copy: p };
  }),
);
