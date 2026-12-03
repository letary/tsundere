// The eager iterator helpers: reduce, toArray, forEach, some, every, find. They step `this`
// with the `next` read once, close it when they stop early or a callback throws, and not when
// a step throws.
const log = [];
function make(n, opts = {}) {
  let i = 0;
  const o = {
    next() {
      log.push("next");
      if (opts.throwAt === i) throw new Error("next threw");
      return i < n ? { value: i++, done: false } : { value: "end", done: true };
    },
    return() {
      log.push("return");
      if (opts.returnThrows) throw new Error("return threw");
      return {};
    },
  };
  return Object.setPrototypeOf(o, Iterator.prototype);
}
// A label ending in "*" shows an error's kind only, where V8's message differs.
function show(label, f) {
  log.length = 0;
  let r;
  try {
    r = f();
    r = typeof r === "object" && r !== null ? JSON.stringify(r) : String(r);
  } catch (e) {
    r = e.constructor.name + (label.endsWith("*") ? "" : ": " + e.message);
  }
  console.log(label, "=>", r, "|", log.join(","));
}

show("reduce", () => make(4).reduce((a, b, i) => a + b * 10 + i));
show("reduce with initial", () => make(3).reduce((a, b, i) => a + "," + b + ":" + i, "s"));
show("reduce of one", () => make(1).reduce(() => "never"));
show("reduce of none", () => make(0).reduce((a, b) => a + b));
show("reduce of none, initial", () => make(0).reduce((a, b) => a + b, 42));
show("reduce, initial undefined", () => make(1).reduce((a, b) => typeof a, undefined));
show("reduce throws", () => make(3).reduce(() => { throw new Error("cb"); }));
show("reduce, not callable", () => make(3).reduce(1));
show("toArray", () => make(3).toArray());
show("toArray, next throws", () => make(3, { throwAt: 1 }).toArray());
show("forEach", () => {
  const seen = [];
  const r = make(3).forEach((v, i) => seen.push(v + "@" + i));
  return [r === undefined, seen.join()];
});
show("forEach throws", () => make(3).forEach(() => { throw new Error("cb"); }));
show("some true", () => make(5).some((v) => v === 2));
show("some false", () => make(3).some((v) => v > 9));
show("some, return throws", () => make(5, { returnThrows: true }).some((v) => v === 1));
show("every true", () => make(3).every((v) => v < 9));
show("every false", () => make(5).every((v) => v < 1));
show("find", () => make(5).find((v, i) => i === 3));
show("find none", () => make(2).find(() => false));
show("find, falsy value found", () => make(3).find((v) => v === 0));
show("some, not callable", () => make(3).some());
show("every on null", () => Iterator.prototype.every.call(null, () => true));
show("find, next throws", () => make(3, { throwAt: 0 }).find(() => true));

// `next` is read once, before the first step.
show("next read once", () => {
  let reads = 0;
  let i = 0;
  const o = Object.setPrototypeOf({
    get next() {
      reads++;
      return () => ({ value: i, done: i++ > 2 });
    },
  }, Iterator.prototype);
  return [o.toArray().join(), reads];
});
// A next that is no function fails at the first step.
show("next not callable*", () => Iterator.prototype.toArray.call({ next: 0 }));

// On builtin iterators.
show("map iterator", () => new Map([[1, 2], [3, 4]]).entries().reduce((a, [k, v]) => a + k * v, 0));
show("string iterator", () => "héllo"[Symbol.iterator]().filter((c) => c !== "l").toArray().join(""));
function* g() {
  try {
    yield 1;
    yield 2;
  } finally {
    log.push("finally");
  }
}
show("generator closed by find", () => g().find((x) => x === 1));
show("generator to the end", () => g().every(() => true));

for (const name of ["reduce", "toArray", "forEach", "some", "every", "find"]) {
  const f = Iterator.prototype[name];
  console.log(name, f.length, f.name);
}
