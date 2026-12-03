// DataView: each of the eight types read and written in both byte orders, views at an offset,
// views that share a buffer with typed arrays, the bounds and the checks; ArrayBuffer's
// byteLength, slice and isView; V8's messages.
const t = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
const hex = (buf) => [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, "0")).join(" ");

const buf = new ArrayBuffer(16);
const dv = new DataView(buf);
print(dv.byteLength, dv.byteOffset, dv.buffer === buf, Object.prototype.toString.call(dv), DataView.length, DataView.name);
// Each type, big-endian (the default) and little-endian.
dv.setInt8(0, -2);
dv.setUint8(1, 300);
dv.setInt16(2, -1234);
dv.setUint16(4, 0xbeef, true);
dv.setInt32(6, -123456789, true);
dv.setUint32(10, 0xdeadbeef);
print(hex(buf));
print(dv.getInt8(0), dv.getUint8(0), dv.getUint8(1), dv.getInt16(2), dv.getInt16(2, true), dv.getUint16(4), dv.getUint16(4, true));
print(dv.getInt32(6), dv.getInt32(6, true), dv.getUint32(10), dv.getUint32(10, true), dv.getUint32(10).toString(16));
const fb = new DataView(new ArrayBuffer(12));
fb.setFloat32(0, 1.5);
fb.setFloat64(4, -0.1, true);
print(hex(fb.buffer), fb.getFloat32(0), fb.getFloat32(0, true), fb.getFloat64(4, true), fb.getFloat64(4));
fb.setFloat32(0, 0.1, true);
print(fb.getFloat32(0, true), fb.getFloat32(0, true) === Math.fround(0.1));
fb.setFloat64(0, NaN);
print(fb.getFloat64(0), Object.is(fb.getFloat64(0), NaN));
fb.setFloat64(0, -0);
print(Object.is(fb.getFloat64(0), -0), fb.getUint8(0));
// Conversions: ToNumber of the value, wrapping for the integers.
dv.setInt8(0, 129);
dv.setUint16(0, -1);
dv.setInt32(4, 2 ** 32 + 7);
dv.setUint8(8, "17");
dv.setUint8(9, { valueOf: () => 5 });
dv.setInt16(10, 1.9);
dv.setInt16(12, NaN);
print(dv.getUint16(0), dv.getInt32(4), dv.getUint8(8), dv.getUint8(9), dv.getInt16(10), dv.getInt16(12));
// The offset is ToIndex: undefined is 0, fractions are cut.
dv.setUint8(undefined, 42);
print(dv.getUint8(), dv.getUint8(0.9), dv.getUint8("0"));

// A view at an offset; views of one buffer see each other's writes.
const shared = new ArrayBuffer(8);
const part = new DataView(shared, 2, 4);
const bytes = new Uint8Array(shared);
part.setUint16(0, 0x0102);
part.setUint16(2, 0x0304, true);
print(part.byteOffset, part.byteLength, bytes.join(), new DataView(shared, 3).byteLength, new DataView(shared, 8).byteLength);
bytes[2] = 0xff;
print(part.getUint8(0), part.getInt8(0), new Uint16Array(shared)[1] === 0x01ff);

// Bounds and checks.
print(t(() => part.getUint8(4)), t(() => part.getUint16(3)), t(() => part.getInt32(1)), t(() => part.getFloat64(0)), t(() => part.setUint8(-1, 0)), t(() => part.getUint8(Infinity)));
print(t(() => new DataView(shared, 9)), t(() => new DataView(shared, -1)), t(() => new DataView(shared, 4, 5)), t(() => new DataView(shared, 0, -1)));
print(t(() => new DataView(1)), t(() => new DataView({})), t(() => new DataView(new Uint8Array(2))), t(() => new DataView()), t(() => DataView(shared)));
print(t(() => DataView.prototype.getInt8.call({}, 0)), t(() => DataView.prototype.setFloat32.call(1, 0, 0)), t(() => DataView.prototype.getUint16.call(new Uint8Array(4), 0)));
const g = (name) => Object.getOwnPropertyDescriptor(DataView.prototype, name).get;
print(t(() => g("byteLength").call({})), t(() => g("buffer").call(5)), t(() => g("byteOffset").call(new ArrayBuffer(1))));
// The value is converted before the bounds are checked; a throwing one leaves the bytes.
print(t(() => part.setUint8(10, { valueOf: () => { throw new Error("value first"); } })), t(() => part.setUint8(10, 1)), bytes.join());

// ArrayBuffer
const ab = new ArrayBuffer(6);
new Uint8Array(ab).set([1, 2, 3, 4, 5, 6]);
print(ab.byteLength, hex(ab.slice(2)), hex(ab.slice(1, 3)), hex(ab.slice(-2)), ab.slice(4, 2).byteLength, ab.slice(0) !== ab, ab.slice().byteLength);
const copy = ab.slice(0, 2);
new Uint8Array(copy)[0] = 99;
print(new Uint8Array(ab)[0], new Uint8Array(copy)[0], copy instanceof ArrayBuffer, Object.prototype.toString.call(copy));
print(ArrayBuffer.isView(dv), ArrayBuffer.isView(new Float32Array(1)), ArrayBuffer.isView(ab), ArrayBuffer.isView([]), ArrayBuffer.isView(), ArrayBuffer.isView.length);
print(t(() => ArrayBuffer.prototype.slice.call({})), t(() => Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength").get.call(new Uint8Array(1))));
print(typeof Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength").get, new ArrayBuffer(0).byteLength, new Float64Array(3).buffer.byteLength);
