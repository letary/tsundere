// ArrayBuffer.prototype.slice makes its result through the species constructor: another
// ArrayBuffer at least as long, not the receiver itself.
const src = new Uint8Array([1, 2, 3, 4, 5]).buffer;
console.log(new Uint8Array(src.slice(1, 3)).join(), src.slice(-2).byteLength, src.slice(4, 1).byteLength);
const big = new Uint8Array([1, 2, 3]).buffer;
big.constructor = { [Symbol.species]: function (n) { return new ArrayBuffer(n + 2); } };
const r = big.slice(1);
console.log(r.byteLength, new Uint8Array(r).join());
for (const make of [(n) => new ArrayBuffer(n - 1), () => ({}), () => same, 5]) {
  var same = new ArrayBuffer(4);
  same.constructor = { [Symbol.species]: typeof make === "function" ? function (n) { return make(n); } : make };
  try { same.slice(0, 2); console.log("no error"); } catch (e) { console.log(e.name); }
}
const nul = new ArrayBuffer(2);
nul.constructor = { [Symbol.species]: null };
console.log(nul.slice().constructor === ArrayBuffer);
const prim = new ArrayBuffer(2);
prim.constructor = "x";
try { prim.slice(); } catch (e) { console.log(e.name); }
