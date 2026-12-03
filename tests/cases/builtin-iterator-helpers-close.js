// The iterator helpers close the iterator they work on whenever they stop early: an argument
// refused, a callback that throws, `return()` on the helper, `take` reaching its limit; they do
// not close it when its own step throws or once it is done. `flatMap` closes its inner iterator
// first.
const log = [];
function make(name, n, opts = {}) {
  let i = 0;
  const o = {
    get next() {
      log.push(name + " get next");
      return function () {
        log.push(name + " next");
        if (opts.throwAt === i) throw new Error(name + " next threw");
        if (opts.nonObject) return 7;
        return i < n ? { value: i++, done: false } : { value: undefined, done: true };
      };
    },
    get return() {
      log.push(name + " get return");
      if (opts.noReturn) return undefined;
      return function () {
        log.push(name + " return");
        if (opts.returnThrows) throw new Error(name + " return threw");
        return opts.returnPrimitive ? 1 : {};
      };
    },
  };
  return Object.setPrototypeOf(o, Iterator.prototype);
}
// A label ending in "*" shows an error's kind only: V8's message there names source text or
// differs from this engine's.
function show(label, f) {
  log.length = 0;
  let r;
  try {
    r = f();
    r = typeof r === "object" && r !== null ? JSON.stringify(r) : String(r);
  } catch (e) {
    r = e.constructor.name + (label.endsWith("*") ? "" : ": " + e.message);
  }
  console.log(label, "=>", r, "|", log.join(", "));
}

// Arguments refused: closed before `next` is read.
show("map(5)", () => make("a", 3).map(5));
show("filter({})", () => make("a", 3).filter({}));
show("flatMap()*", () => make("a", 3).flatMap());
show("take(NaN)", () => make("a", 3).take(NaN));
show("take(-1)", () => make("a", 3).take(-1));
show("drop(-1)", () => make("a", 3).drop(-1));
show("drop(valueOf throws)", () => make("a", 3).drop({ valueOf() { throw new Error("vo"); } }));
show("map(5), return throws", () => make("a", 3, { returnThrows: true }).map(5));
show("map on 1", () => Iterator.prototype.map.call(1, (x) => x));
show("take, valueOf order", () => make("a", 3).take({ valueOf() { log.push("valueOf"); return 1; } }).next());

// A callback that throws closes; a step that throws does not.
show("map throws", () => make("a", 3).map(() => { throw new Error("cb"); }).next());
show("filter throws", () => make("a", 3).filter(() => { throw new Error("cb"); }).next());
show("next throws", () => make("a", 3, { throwAt: 0 }).map((x) => x).next());
show("next non-object", () => make("a", 3, { nonObject: true }).map((x) => x).next());
show("callback throws, return throws", () => make("a", 3, { returnThrows: true }).map(() => { throw new Error("cb"); }).next());

// return() on the helper.
show("return before start", () => make("a", 3).map((x) => x).return());
show("return after a value", () => {
  const h = make("a", 3).map((x) => x);
  h.next();
  return [h.return(), h.next()];
});
show("return when done", () => {
  const h = make("a", 1).map((x) => x);
  h.next();
  h.next();
  return h.return();
});
show("return, no return method", () => {
  const h = make("a", 3, { noReturn: true }).filter(() => true);
  h.next();
  return h.return();
});
show("return throws", () => {
  const h = make("a", 3, { returnThrows: true }).drop(1);
  h.next();
  return h.return();
});
show("return gives 1*", () => {
  const h = make("a", 3, { returnPrimitive: true }).map((x) => x);
  h.next();
  return h.return();
});
show("done after return throws", () => {
  const h = make("a", 3, { returnThrows: true }).map((x) => x);
  h.next();
  try { h.return(); } catch {}
  return h.next();
});

// take reaching its limit closes; running out does not.
show("take(1) twice", () => {
  const h = make("a", 3).take(1);
  return [h.next(), h.next(), h.next()];
});
show("take(5) of 1", () => make("a", 1).take(5).toArray());
show("take(0)", () => make("a", 3).take(0).next());

// flatMap: the inner iterator closes first, then the outer one.
show("flatMap return", () => {
  const h = make("outer", 2).flatMap(() => make("inner", 3));
  h.next();
  return h.return();
});
show("flatMap inner return throws", () => {
  const h = make("outer", 2).flatMap(() => make("inner", 3, { returnThrows: true }));
  h.next();
  return h.return();
});
show("flatMap inner next throws", () => make("outer", 2).flatMap(() => make("inner", 3, { throwAt: 0 })).next());
show("flatMap mapper gives 5", () => make("outer", 2).flatMap(() => 5).next());
show("flatMap mapper gives a string", () => make("outer", 2).flatMap(() => "ab").next());
show("flatMap, iterator without Symbol.iterator", () => make("outer", 1).flatMap(() => ({ next() { return { done: true }; } })).toArray());
show("flatMap, Symbol.iterator not callable*", () => make("outer", 1).flatMap(() => ({ [Symbol.iterator]: 1 })).next());

// A helper that is running cannot be reentered.
let h;
show("reentered next", () => {
  h = [1, 2].values().map(() => h.next());
  return h.next();
});
show("reentered return", () => {
  h = [1, 2].values().map(() => h.return());
  return h.next();
});
show("after the reentry", () => h.next());

// next and return on something that is no helper.
const hp = Object.getPrototypeOf([].values().map((x) => x));
show("next on {}", () => hp.next.call({}));
show("return on an array", () => hp.return.call([]));
show("next on undefined", () => hp.next.call(undefined));
