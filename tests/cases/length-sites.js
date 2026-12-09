// `x.length` at one site for arrays, typed arrays and strings (`GetArrLen` answers the three),
// then for objects whose `length` is a property of their own or of their prototype, a getter, a
// function's, or nothing.
function len(x) {
  return x.length;
}
const xs = [[1, 2, 3], new Float32Array(5), "hello", "", new Uint8Array(0), [], "é😀"];
const out = [];
for (let k = 0; k < 2; k++) for (const x of xs) out.push(len(x));
print(out.join());
class WithLength {
  get length() {
    return 42;
  }
}
const others = [{ length: 7 }, Object.create({ length: 8 }), new WithLength(), function (a, b) {}, {}, Object.create(Float32Array.prototype)];
const more = [];
for (const x of others) {
  try {
    more.push(len(x));
  } catch (e) {
    more.push(e.constructor.name);
  }
}
for (const x of xs) more.push(len(x));
print(more.join());
// A typed array's and a string's `length` at sites of their own.
function typedLen(t) {
  let s = 0;
  for (let i = 0; i < t.length; i++) s += t[i];
  return s + t.length;
}
function strLen(str) {
  let n = 0;
  for (let i = 0; i < str.length; i++) n += str.charCodeAt(i) & 1;
  return n + str.length;
}
print(typedLen(new Float64Array([1, 2, 3])), typedLen(new Int16Array(4).fill(2)), strLen("abcdef"), strLen(""));
// A subarray's length, and a string wrapper object's.
print(len(new Float32Array(10).subarray(2, 5)), len(new String("abc")));
