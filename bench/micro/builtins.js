// Micro benchmarks of the builtins that walk a whole value natively: `JSON.stringify` and
// `JSON.parse` on what an API answers with (an array of records) and on one kind of value at a
// time (strings, doubles, integers, records of integers, empty objects, nulls, one long string),
// and `Array.prototype.sort` of numbers with the usual comparator and without one. Each row is
// the best of 5 runs after one to warm up, in whole milliseconds, with a checksum that must
// agree across engines. Not one of bench/run.ts's programs (it prints a table of its own):
// `tsun-dev run bench/micro/builtins.js`, `node --jitless bench/micro/builtins.js` for V8's
// interpreter, `BUN_JSC_useJIT=0 bun bench/micro/builtins.js` for JavaScriptCore's.
const out = (s) => (typeof print === "function" ? print(s) : console.log(s));
const time = (name, f) => {
  f();
  let best = 1e9;
  let r = 0;
  for (let k = 0; k < 5; k++) {
    const t = Date.now();
    r = f();
    const d = Date.now() - t;
    if (d < best) best = d;
  }
  out(`${name.padEnd(42)}${String(best).padStart(4)} ms  (${r})`);
};
// A pair of rows: `stringify` of the value, `parse` of its text.
const json = (name, value, times, space) => {
  const text = JSON.stringify(value, null, space);
  time(`stringify, ${name} x ${times}`, () => {
    let n = 0;
    for (let i = 0; i < times; i++) n += JSON.stringify(value, null, space).length;
    return n;
  });
  time(`parse, ${name} x ${times}`, () => {
    let n = 0;
    for (let i = 0; i < times; i++) {
      const v = JSON.parse(text);
      n += typeof v === "string" ? v.length : v.length === undefined ? v.items.length : v.length;
    }
    return n;
  });
};
const list = (n, f) => {
  const a = [];
  for (let i = 0; i < n; i++) a.push(f(i));
  return a;
};

const items = list(2000, (i) => ({
  id: i,
  name: "item " + i,
  price: i * 1.25,
  tags: ["a", "b", "c"],
  owner: { id: i % 17, name: "user" + (i % 17), active: i % 2 === 0 },
  note: null,
}));
json("2000 records", { ok: true, total: items.length, items }, 20);
json("50k strings", list(50000, (i) => "line " + i + " of some text, plain ascii"), 5);
json("100k doubles", list(100000, (i) => i * 0.37), 5);
json("100k integers", list(100000, (i) => i), 5);
json("20k {5 integers}", list(20000, (i) => ({ a: i, b: 2, c: 3, d: 4, e: 5 })), 5);
json("100k {}", list(100000, () => ({})), 5);
json("100k nulls", list(100000, () => null), 5);
json("a string of 1 MB", "x".repeat(1 << 20), 5);
json("20k strings, non-Latin-1", list(20000, (i) => "строка " + i + " — текст 文字"), 5);
json("2000 records, indent 2", items, 5, 2);

const numbers = list(200000, (i) => (i * 7919) % 100003);
time("sort((p, q) => p - q), 200k", () => {
  const b = numbers.slice();
  b.sort((p, q) => p - q);
  return b[0] + b[b.length - 1];
});
time("sort((p, q) => q - p), 200k", () => {
  const b = numbers.slice();
  b.sort((p, q) => q - p);
  return b[0] + b[b.length - 1];
});
time("sort(), 200k numbers", () => {
  const b = numbers.slice();
  b.sort();
  return b[1];
});
