// Setting an array's `length`: a shorter one drops the elements past it, the same one changes
// nothing, one that is not a valid length is a RangeError. The value converts twice (ToUint32,
// then ToNumber), as in JS.
const a = [1, 2, 3, 4, 5];
a.length = 3;
print(a.length, a.join(), a[3]);
a.length = 3;
print(a.length, a.join());
a["length"] = 1;
print(a.length, a.join());
let calls = 0;
const n = { valueOf() { calls++; return 0; } };
a.length = n;
print(a.length, calls);
for (const bad of [-1, 1.5, 2 ** 32, NaN]) {
  try {
    [1].length = bad;
  } catch (e) {
    print(e.name, e.message);
  }
}
const b = [{ x: 1 }, { x: 2 }];
b.length = "1";
print(b.length, b[0].x);
const key = { toString() { return "length"; } };
b[key] = 0;
print(b.length);
