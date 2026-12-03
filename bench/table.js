// Objects used as tables: one object filled with tens of thousands of distinct keys, read back,
// updated, a share of them deleted and the rest enumerated; many small tables whose keys differ
// from one table to the next; a JSON round trip of a wide object.
function bigTable(n) {
  const t = {};
  for (let i = 0; i < n; i++) t["k" + i] = i;
  let sum = 0;
  for (let i = 0; i < n; i++) sum += t["k" + i];
  for (let i = 0; i < n; i += 3) t["k" + i] += 7;
  for (let i = 0; i < n; i += 4) delete t["k" + i];
  const keys = Object.keys(t);
  sum += keys.length + keys[keys.length - 1].length;
  for (const k in t) sum += t[k] & 15;
  return sum;
}

function smallTables(n) {
  let sum = 0;
  for (let i = 0; i < n; i++) {
    const t = {};
    t["a" + (i % 1009)] = i;
    t["b" + (i % 401)] = 1;
    t["c" + (i % 7)] = 2;
    for (const k in t) sum += t[k];
  }
  return sum;
}

function wideJson(n) {
  const o = {};
  for (let i = 0; i < n; i++) o["field" + i] = i % 3 === 0 ? "v" + i : i;
  const text = JSON.stringify(o);
  const back = JSON.parse(text);
  return text.length + Object.keys(back).length + back.field1 + back.field0.length;
}

function main() {
  let checksum = 0;
  for (let round = 0; round < 4; round++) {
    checksum += bigTable(40000 + round);
    checksum += smallTables(25000);
    checksum += wideJson(15000 + round);
  }
  return checksum;
}
