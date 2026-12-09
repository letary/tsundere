// Keys that are doubles holding an int32 (from `/`, from a Float32Array, -0) read and write what
// the int32 does, on every kind of receiver: an array (with holes, frozen, past its end, with an
// index on its prototype), a typed array, a string, a plain object, a proxy; a double that is no
// int32 is the property named by its text.
const half = (n) => n / 2;
const a = [10, 20, 30, 40];
const f32 = new Float32Array([1.5, 2.5, 3.5]);
const idx = new Float32Array([0, 2, 1]);
print(a[half(4)], a[idx[1]], a[-0], f32[half(2)], f32[idx[2]], f32[-0], "abc"[half(4)], "abc"[-0]);
print(a[half(9)], a[half(8)], f32[half(6)], "abc"[half(6)], a[2 ** 31], a[-1 / 1], a[0 / 0]);
a[half(2)] = 21;
a[idx[0]] = 11;
f32[half(4)] = 9;
f32[idx[2]] = 7;
a[half(8)] = 50;
print(a.join(), Array.from(f32).join());
const holes = [1, , 3];
Array.prototype[1] = "from the prototype";
print(holes[half(2)], holes[2 / 1]);
delete Array.prototype[1];
const frozen = Object.freeze([1, 2, 3]);
try {
  frozen[half(2)] = 5;
} catch (e) {
  print(e.constructor.name);
}
print(frozen.join());
const obj = { 3: "three", "1.5": "one and a half", NaN: "nan" };
print(obj[half(6)], obj[3 / 2], obj[0 / 0], obj[-0]);
obj[half(8)] = "four";
print(obj[4], Object.keys(obj).join());
const seenKeys = [];
const proxy = new Proxy([5, 6, 7], {
  get(t, k, r) {
    seenKeys.push(typeof k + ":" + String(k));
    return Reflect.get(t, k, r);
  },
  set(t, k, v, r) {
    seenKeys.push("set " + typeof k + ":" + String(k));
    return Reflect.set(t, k, v, r);
  },
});
print(proxy[half(2)], proxy[-0]);
proxy[half(4)] = 70;
print(seenKeys.join(), proxy[2]);
// A compound assignment with a double key: the read and the write of one element.
const c = [1, 2, 3];
c[half(2)] += 10;
c[half(4)]++;
print(c.join());
