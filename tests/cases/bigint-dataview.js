// DataView's 64-bit BigInt accessors: getBigInt64 / getBigUint64 / setBigInt64 / setBigUint64 in
// both byte orders, at aligned and unaligned offsets, in a view at an offset of its buffer; the
// wrap of a store (its low 64 bits), the order of the conversions (the index, then ToBigInt of the
// value, then the bounds), the bounds and the receiver checks; the bytes shared with typed arrays.
const t = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
const hex = (buf) => [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, "0")).join(" ");

const buf = new ArrayBuffer(24);
const dv = new DataView(buf);
dv.setBigInt64(0, -2n);
dv.setBigUint64(8, 0x0102030405060708n, true);
dv.setBigInt64(15, 2n ** 63n + 5n, true);
print(hex(buf));
print(dv.getBigInt64(0), dv.getBigUint64(0), dv.getBigInt64(0, true), dv.getBigUint64(0, true));
print(dv.getBigUint64(8).toString(16), dv.getBigUint64(8, true).toString(16), dv.getBigInt64(15, true), dv.getBigUint64(15, true), dv.getBigInt64(16));
for (let at = 0; at <= 16; at += 3) {
  dv.setBigUint64(at, BigInt(at) * 0x1111_1111_1111_1111n, at % 2 === 0);
  print(at, dv.getBigUint64(at, at % 2 === 0).toString(16), dv.getBigInt64(at, at % 2 === 0), dv.getBigInt64(at, at % 2 === 1));
}
const wrap = [0n, -1n, 2n ** 64n, 2n ** 64n + 1n, -(2n ** 63n) - 1n, 2n ** 100n - 1n, true, "0x7f", { valueOf: () => -3n }];
for (const v of wrap) {
  dv.setBigInt64(4, v);
  const a = dv.getBigInt64(4);
  dv.setBigUint64(4, v, true);
  print(String(v), a, dv.getBigUint64(4, true), dv.getBigInt64(4, true));
}
// A view at an offset of its buffer; the typed arrays over the same bytes.
const big = new BigInt64Array(4);
const at8 = new DataView(big.buffer, 8, 16);
at8.setBigInt64(0, -5n, true);
at8.setBigUint64(8, 2n ** 64n - 2n);
print(big.join(), new BigUint64Array(big.buffer).join(), new Uint8Array(big.buffer, 8, 8).join(","), at8.getBigInt64(8), at8.byteOffset);
const f = new Float64Array(big.buffer);
f[0] = -0;
print(new DataView(big.buffer).getBigUint64(0, true).toString(16), new DataView(f.buffer).getBigInt64(0), big[0]);
// Conversions and bounds, and their order.
const order = [];
const idx = { valueOf: () => (order.push("index"), 20) };
const val = { valueOf: () => (order.push("value"), 1n) };
print(t(() => dv.setBigInt64(idx, val)), order.join(","));
print(t(() => dv.setBigInt64(0, 1)), t(() => dv.setBigUint64(0, 1.5)), t(() => dv.setBigInt64(0, "x")), t(() => dv.setBigInt64(0, undefined)), t(() => dv.setBigInt64(0, Symbol("q"))));
print(t(() => dv.getBigInt64(17)), t(() => dv.getBigUint64(-1)), t(() => dv.setBigUint64(24, 0n)), t(() => dv.getBigInt64(Infinity)), dv.getBigInt64(16.9) === dv.getBigInt64(16), t(() => dv.getBigInt64("3")));
print(t(() => dv.setBigInt64(30, 1)), t(() => new DataView(new ArrayBuffer(7)).getBigUint64(0)), new DataView(new ArrayBuffer(8)).getBigUint64(0));
print(t(() => DataView.prototype.getBigInt64.call(new BigInt64Array(1), 0)), t(() => DataView.prototype.setBigUint64.call({}, 0, 0n)));
print(DataView.prototype.getBigInt64.length, DataView.prototype.setBigInt64.length, DataView.prototype.getBigUint64.name, DataView.prototype.setBigUint64.name);
print(typeof dv.setBigInt64(0, 1n), typeof dv.getBigUint64(0));
