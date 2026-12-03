// Typed arrays: construction from a length, an array, an iterable, a buffer; element conversion
// per type; views that share a buffer; the properties and the methods they have.
const f = new Float32Array(4);
f[0] = 1.5;
f[1] = 0.1;
f[2] = "3";
f[9] = 7;
print(f.length, f[0], f[1] === 0.1, Math.round(f[1] * 1e6), f[2], f[3], f[9], f[-1], f.byteLength, f.byteOffset, Float32Array.BYTES_PER_ELEMENT, f.BYTES_PER_ELEMENT);
print(typeof f, Array.isArray(f), f instanceof Float32Array, Object.prototype.toString.call(f), f.buffer instanceof ArrayBuffer, f.buffer === f.buffer);

const conv = [300, -1, 1.9, -1.9, NaN, 2 ** 32 + 5, "12", true, null, undefined, 127.5, 128.5];
for (const T of [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array]) {
  const t = new T(conv);
  print(T.name, T.BYTES_PER_ELEMENT, t.length, t.join(","));
}

// Views of one buffer.
const buffer = new ArrayBuffer(8);
const bytes = new Uint8Array(buffer);
const words = new Uint16Array(buffer, 2, 2);
const whole = new Uint32Array(buffer);
bytes.set([1, 2, 3, 4, 5, 6, 7, 8]);
print(bytes.join(""), words.length, words.byteOffset, words[0] === 3 + 4 * 256, whole.length, whole[1] === 5 + 6 * 256 + 7 * 65536 + 8 * 16777216);
words[1] = 0xffff;
print(bytes[4], bytes[5], bytes.subarray(2, 6).join(","), bytes.subarray(-2).length, bytes.subarray(2).byteOffset);
const sub = bytes.subarray(1, 4);
sub[0] = 99;
const copy = bytes.slice(1, 4);
copy[0] = 11;
print(bytes[1], sub.length, copy.join(","), copy.buffer === bytes.buffer, sub.buffer === bytes.buffer);

// From iterables and array-likes; loops; the borrowed array methods.
function* gen() {
  yield 1;
  yield 2;
  yield 3;
}
const fromGen = new Int16Array(gen());
const fromLike = new Float64Array({ length: 3, 0: 0.5, 2: 2.5 });
const fromTyped = new Uint8Array(new Float32Array([1.7, 255.9, 256]));
print(fromGen.join(), fromLike.join(), fromTyped.join());
let sum = 0;
const big = new Float32Array(1000);
for (let i = 0; i < big.length; i++) big[i] = i * 0.5;
for (let i = 0; i < big.length; i++) sum += big[i];
for (const v of big.subarray(0, 4)) sum += v;
print(sum, [...big.subarray(1, 4)].join(), big.indexOf(2.5), big.includes(499.5), big.at(-1));
const ints = new Int32Array([5, 1, 4]);
print(
  ints.reduce((a, b) => a + b, 0),
  ints.find((v) => v > 3),
  ints.some((v) => v === 1),
  ints.every((v) => v > 1),
  ints.fill(7, 1).join(),
  ints.reverse().join(),
  String(ints),
  JSON.stringify(ints),
  Object.keys(ints).join(),
);
let seen = "";
ints.forEach((v, i) => (seen += i + ":" + v + " "));
for (const [i, v] of ints.entries()) seen += i + "=" + v + " ";
print(seen);

// Errors.
for (const bad of [
  () => Float32Array(2),
  () => new Float32Array(-1),
  () => new Uint16Array(new ArrayBuffer(3)),
  () => new Uint16Array(new ArrayBuffer(4), 1),
  () => new Uint32Array(new ArrayBuffer(8), 4, 2),
  () => new Uint8Array(4).set([1, 2, 3], 2),
  () => ArrayBuffer(4),
]) {
  try {
    bad();
    print("no error");
  } catch (e) {
    print(e.constructor.name);
  }
}
