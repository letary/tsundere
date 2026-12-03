// Map and Set: a map keyed by strings and one keyed by integers (set, get, has, delete, a share
// deleted and added back), set membership, and iteration with forEach and for..of (over the
// entries, the keys and a set's values).
function stringKeys(n) {
  const m = new Map();
  for (let i = 0; i < n; i++) m.set("key" + i, i);
  let sum = 0;
  for (let i = 0; i < n; i++) sum += m.get("key" + i);
  for (let i = 0; i < n; i += 3) m.delete("key" + i);
  for (let i = 0; i < n; i++) if (m.has("key" + i)) sum += 1;
  for (let i = 0; i < n; i += 3) m.set("key" + i, -i);
  return sum + m.size;
}

function intKeys(n) {
  const m = new Map();
  for (let i = 0; i < n; i++) m.set(i * 7, i);
  let sum = 0;
  for (let k = 0; k < 4; k++) {
    for (let i = 0; i < n; i++) sum += m.get(i * 7);
    for (let i = 0; i < n; i += 2) m.delete(i * 7);
    for (let i = 0; i < 2 * n; i++) if (m.has(i * 7)) sum += 1;
    for (let i = 0; i < n; i += 2) m.set(i * 7, i + k);
  }
  return sum + m.size;
}

function membership(n) {
  const s = new Set();
  for (let i = 0; i < n; i++) s.add((i * 31) % (2 * n));
  let hits = 0;
  for (let k = 0; k < 8; k++) {
    for (let i = 0; i < 2 * n; i++) if (s.has(i)) hits += 1;
  }
  for (let i = 0; i < n; i += 2) s.delete(i);
  for (let i = 0; i < 2 * n; i++) if (s.has(i)) hits += 1;
  return hits + s.size;
}

function iterate(n, rounds) {
  const m = new Map();
  const s = new Set();
  for (let i = 0; i < n; i++) {
    m.set(i, i & 255);
    s.add(i * 3);
  }
  let sum = 0;
  for (let r = 0; r < rounds; r++) {
    m.forEach((v, k) => {
      sum += v;
    });
    for (const [k, v] of m) sum += k & v;
    for (const k of m.keys()) sum += k & 7;
    for (const v of s) sum += v & 3;
  }
  return sum;
}

function main() {
  let sum = 0;
  for (let r = 0; r < 4; r++) {
    sum += stringKeys(20000);
    sum += intKeys(20000);
    sum += membership(20000);
  }
  sum += iterate(10000, 20);
  return sum;
}
