// JSON.parse(JSON.stringify(x)) keeps what JSON can hold: the structure, the order of names,
// numbers (to the last bit), strings (escapes, non-ASCII, surrogate pairs), with and without an
// indent; what JSON cannot hold (undefined, functions, NaN) comes back as JS says.
const show = (v) => JSON.stringify(v);
const values = [
  0,
  -1,
  0.1,
  1 / 3,
  1e21,
  5e-324,
  1.7976931348623157e308,
  -2147483648,
  2147483648,
  9007199254740991,
  "",
  "plain",
  'quote " backslash \\ slash /',
  "\b\f\n\r\t\u0001\u001f",
  "é日本😀",
  "\ud800 lone",
  true,
  false,
  null,
  [],
  {},
  [1, [2, [3, [4]]]],
  { a: { b: { c: { d: "deep" } } } },
  { list: [{ id: 1, tags: ["x", "y"] }, { id: 2, tags: [] }], meta: { count: 2, ok: true } },
  { 3: "c", 1: "a", b: 2, a: 1 },
];
let same = 0;
for (let i = 0; i < values.length; i++) {
  const v = values[i];
  const text = JSON.stringify(v);
  const back = JSON.parse(text);
  const again = JSON.stringify(back);
  const indented = JSON.stringify(JSON.parse(JSON.stringify(v, null, 2)));
  if (again === text && indented === text) same++;
  else print("differs:", text, again, indented);
}
print(same, values.length);
// numbers come back exactly
const nums = [0.1 + 0.2, 1 / 7, 123.456, -0.000001234, 9007199254740994, 1e-7, 4.35, 0.000001];
print(nums.every((n) => JSON.parse(JSON.stringify(n)) === n), show(nums));
print(1 / JSON.parse(JSON.stringify(-0)), JSON.parse(JSON.stringify([0 / 0, 1 / 0]))[1], show(JSON.parse(JSON.stringify({ u: undefined, f: () => 1, n: 0 / 0 }))));
// a built structure survives, keys and all
const table = [];
for (let i = 0; i < 20; i++) table.push({ id: i, name: "row" + i, even: i % 2 === 0, score: i * 1.25, children: i % 5 === 0 ? [{ id: i * 10 }] : [] });
const copy = JSON.parse(JSON.stringify(table));
print(copy.length, copy[10].children[0].id, copy[19].score, Object.keys(copy[0]).join(","), copy !== table, copy[0] !== table[0]);
print(JSON.stringify(copy) === JSON.stringify(table), copy.filter((r) => r.even).length, copy.map((r) => r.children.length).reduce((a, b) => a + b));
// a document with an indent parses back to the same thing
const pretty = JSON.stringify({ title: "t", items: [1, { two: [2] }], empty: {}, none: [] }, null, "\t");
print(pretty);
print(show(JSON.parse(pretty)));
