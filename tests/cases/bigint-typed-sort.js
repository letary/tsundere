// The sort of BigInt64Array and BigUint64Array: the default order is the values' (signed for one,
// unsigned for the other: the same bits sort differently), stable, with a comparator, toSorted;
// the comparator's result through ToNumber (a BigInt there is its TypeError).
const t = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
const vals = [5n, -1n, 0n, 2n ** 63n - 1n, -(2n ** 63n), 3n, -1n, 2n ** 62n, -7n, 0n, 1n];
const s = new BigInt64Array(vals);
const u = new BigUint64Array(vals);
print(s.slice().sort().join(" "));
print(u.slice().sort().join(" "));
print(s.toSorted((a, b) => (a < b ? 1 : a > b ? -1 : 0)).join(" "));
print(u.toSorted((a, b) => Number(b % 10n) - Number(a % 10n)).join(" "));
print(s.join(" ") === new BigInt64Array(vals).join(" "), s.sort() === s, s.join(" "));
// Stable: equal keys keep their order.
const keys = new BigInt64Array([30n, 11n, 20n, 31n, 10n, 21n, 32n, 12n, 22n]);
print(keys.sort((a, b) => Number(a / 10n - b / 10n)).join(" "));
print(t(() => keys.sort((a, b) => a - b)), t(() => keys.sort(1)), t(() => BigInt64Array.prototype.sort.call([2n, 1n])));
// Many elements: the merge's runs.
const n = 200;
const many = new BigUint64Array(n);
for (let i = 0; i < n; i++) many[i] = BigInt((i * 7919) % n) * 0x1_0000_0001n - 3n;
const sorted = many.toSorted();
let ok = true;
for (let i = 1; i < n; i++) if (sorted[i - 1] > sorted[i]) ok = false;
print(ok, sorted[0], sorted[n - 1], many[0]);
const signed = new BigInt64Array(many.buffer).toSorted();
print(signed[0], signed[n - 1], signed.every((x, i) => i === 0 || signed[i - 1] <= x));
