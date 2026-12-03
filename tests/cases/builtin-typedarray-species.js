// slice, map, filter and subarray make their result through the receiver's species constructor
// (TypedArraySpeciesCreate): `constructor[Symbol.species]`, the default when undefined, a
// TypeError when it is no constructor or makes no typed array (or one too short); slice of the
// same type copies the bytes (a NaN keeps its bits).
const log = [];
const sample = new Int16Array([1, 2, 3, 4]);
console.log(sample.slice(1).constructor === Int16Array, sample.map((x) => x * 2).join(), sample.filter((x) => x > 2).join(), sample.subarray(2).join());
const other = new Int16Array([5, 6, 7]);
other.constructor = { [Symbol.species]: Float64Array };
console.log(other.slice(0, 2).constructor.name, other.map((x) => x / 2).join(), other.filter(() => true).constructor.name);
try { other.subarray(1); } catch (e) { console.log("subarray", e.name); }
const evens = new Uint8Array([1, 2, 3, 4]);
evens.constructor = {
  [Symbol.species]: function (n) {
    log.push(typeof n === "number" ? "len " + n : "view");
    return typeof n === "number" ? new Uint8Array(n + 1) : new Uint8Array(arguments[0], arguments[1], arguments[2]);
  },
};
console.log(evens.slice(1, 3).join(), evens.filter((x) => x % 2 === 0).join(), evens.subarray(1, 2).join(), log.join());
for (const species of [5, () => 1, function () { return new Int8Array(0); }, function () { return [1, 2]; }]) {
  const t = new Int8Array([1, 2]);
  t.constructor = { [Symbol.species]: species };
  try { t.slice(); console.log("no error"); } catch (e) { console.log(e.name); }
}
const bad = new Int8Array(2);
bad.constructor = 5;
try { bad.map((x) => x); } catch (e) { console.log(e.name); }
const undef = new Int8Array([9]);
undef.constructor = undefined;
console.log(undef.slice().constructor === Int8Array);
const nulls = new Int8Array([9]);
nulls.constructor = { [Symbol.species]: null };
console.log(nulls.map((x) => x).constructor === Int8Array);
// The filter callback runs before the species constructor is asked.
const order = [];
const f = new Int8Array([1, 2]);
f.constructor = { get [Symbol.species]() { order.push("species"); return Int8Array; } };
f.filter(() => { order.push("cb"); return true; });
console.log(order.join());
// Bytes: a NaN with a payload survives slice of the same type.
const bytes = new Uint8Array([1, 0, 0xc0, 0x7f, 0xff, 0xff, 0xff, 0xff]);
const fl = new Float32Array(bytes.buffer);
console.log(Array.from(new Uint8Array(fl.slice().buffer)).join());
