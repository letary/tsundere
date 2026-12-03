// An element at a constant index (`a[0]`, `a["1"]`) of every kind of receiver: an array, past
// its end, a string, a plain object with numeric keys, a typed array, an accessor on the
// prototype, a negative or fractional constant (a property, not an index), and a missing value.
const a = [10, 20, 30];
print(a[0], a[2], a[3], a["1"], a[127], a[-1], a[1.5], a[-0]);
const s = "hey";
print(s[0], s[2], s[3], "x"[0]);
const o = { 0: "zero", 1: "one", "-1": "minus", 1.5: "half", 127: "last" };
print(o[0], o[1], o[-1], o[1.5], o[127], o[2]);
const t = new Float64Array([1.5, 2.5]);
print(t[0], t[1], t[2]);
class P {
  get 0() {
    return "getter";
  }
}
print(new P()[0]);
const m = [[1, 2], [3, 4]];
print(m[1][0] + m[0][1], m[0][0] * m[1][1]);
let sum = 0;
const v = [1, 2, 3];
for (let i = 0; i < 1000; i++) sum += v[0] + v[1] * v[2];
print(sum);
for (const x of [null, undefined]) {
  try {
    print(x[0]);
  } catch (e) {
    print(e instanceof TypeError);
  }
}
