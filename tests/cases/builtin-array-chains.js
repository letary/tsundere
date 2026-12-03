// Builtins chained the way real code chains them: entries filtered, mapped and sorted; a word
// count; grouping with reduce; a JSON round trip of the result; a small table report.
const show = (v) => JSON.stringify(v);
const scores = { ann: 81, bob: 67, cid: 92, dee: 67, eve: 74 };
const passed = Object.entries(scores)
  .filter((e) => e[1] >= 70)
  .map((e) => e[0].toUpperCase() + "=" + e[1])
  .sort();
print(show(passed));
const ranked = Object.keys(scores)
  .map((name) => ({ name: name, score: scores[name] }))
  .sort((a, b) => b.score - a.score || (a.name < b.name ? -1 : 1))
  .map((r, i) => i + 1 + ". " + r.name);
print(ranked.join(" | "));
// a word count over an array of strings
const lines = ["the cat sat", "on the mat", "the end"];
function words(line) {
  const out = [];
  let start = 0;
  for (let i = 0; i <= line.length; i++) {
    if (i === line.length || line[i] === " ") {
      if (i > start) out.push(line.slice(start, i));
      start = i + 1;
    }
  }
  return out;
}
const counts = lines.flatMap(words).reduce((acc, w) => {
  acc[w] = (acc[w] || 0) + 1;
  return acc;
}, {});
const top = Object.entries(counts)
  .sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1))
  .slice(0, 3);
print(show(counts), show(top), Object.values(counts).reduce((a, b) => a + b));
// grouping
const items = [
  { kind: "fruit", name: "apple", price: 3 },
  { kind: "veg", name: "leek", price: 2 },
  { kind: "fruit", name: "pear", price: 4 },
  { kind: "veg", name: "kale", price: 5 },
  { kind: "nut", name: "pecan", price: 9 },
];
const groups = items.reduce((acc, it) => {
  if (!Object.hasOwn(acc, it.kind)) acc[it.kind] = [];
  acc[it.kind].push(it.name);
  return acc;
}, {});
const totals = Object.fromEntries(Object.entries(groups).map((e) => [e[0], e[1].length]));
print(show(groups), show(totals), Object.keys(groups).length);
const cheapest = items.toSorted((a, b) => a.price - b.price).at(0).name;
const priciest = items.findLast((it) => it.price > 4).name;
print(cheapest, priciest, items.some((it) => it.kind === "nut"), items.every((it) => it.price > 1), items.findIndex((it) => it.name === "kale"));
// a JSON round trip keeps the structure
const doc = { title: "report", groups: groups, totals: totals, flags: [true, false, null], ratio: 0.25, nested: [[1, [2]], { deep: { deeper: [] } }] };
const text = JSON.stringify(doc);
const back = JSON.parse(text);
print(JSON.stringify(back) === text, back.groups.fruit.join("+"), back.nested[0][1][0], Array.isArray(back.flags), Object.keys(back).join(","));
print(JSON.stringify(JSON.parse(JSON.stringify(doc, null, 2))) === text, JSON.stringify(doc, ["title", "ratio"]));
// a small table, padded with the builtins at hand
const rows = Object.entries(totals).map((e) => [e[0], "" + e[1]]);
const width = rows.reduce((w, r) => Math.max(w, r[0].length), 0);
const table = rows
  .map((r) => {
    let name = r[0];
    while (name.length < width) name += ".";
    return name + " " + r[1];
  })
  .join("\n");
print(table);
// unique values, in first-seen order, then reversed and flattened back
const seen = [3, 1, 3, 2, 1, 4].filter((v, i, arr) => arr.indexOf(v) === i);
print(show(seen), show(seen.toReversed()), show([seen, [seen.length]].flat()), seen.includes(4), seen.lastIndexOf(3));
// a stack and a queue with push / pop / shift / unshift / splice
const ops = [];
const deque = [2, 3];
deque.unshift(1);
deque.push(4);
ops.push(deque.shift(), deque.pop());
deque.splice(1, 0, 2.5);
print(show(ops), show(deque), deque.length);
