// Sorting: numbers by the usual comparators (`(a, b) => a - b`, `b - a`) and in the default order
// (by their text), records by a field, strings in the default order.
function numbers(n, seed) {
  const a = [];
  for (let i = 0; i < n; i++) {
    seed = (seed * 1103515245 + 12345) & 0x7fffffff;
    a.push(seed % 1000003);
  }
  return a;
}

function main() {
  let checksum = 0;
  for (let round = 0; round < 2; round++) {
    const a = numbers(200000, 12345 + round);
    const up = a.slice().sort((p, q) => p - q);
    const down = a.slice().sort((p, q) => q - p);
    const text = a.slice().sort();
    checksum += up[0] + up[up.length - 1] + down[1] + text[2] + text[text.length - 2];
    const records = [];
    for (let i = 0; i < 30000; i++) records.push({ id: i, score: a[i] % 5000, name: "n" + a[i] });
    records.sort((x, y) => x.score - y.score || y.id - x.id);
    checksum += records[0].id + records[records.length - 1].id;
    const names = records.map((r) => r.name).sort();
    checksum += names[0].length + names[names.length - 1].length + Number(names[7].slice(1));
  }
  return checksum;
}
