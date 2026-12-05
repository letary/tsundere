// @engine: an array of more holes than one operation may add is a RangeError that says so, where node makes a sparse array.
// The engine's arrays keep their elements in one block, holes included (object.rs, `MAX_GAP`): a
// write or a `length` that would add more than 2^24 holes at once throws, and the array stays as
// it was. A gap below the limit is an ordinary array with holes. The program goes on after it.
const t = (what, f) => {
  try {
    print(what, "made", f());
  } catch (e) {
    print(what, e.name, e.message);
  }
};
const a = [1, 2];
t("a write far past the end", () => {
  a[50000000] = 1;
  return a.length;
});
t("a long length", () => {
  a.length = 4294967295;
  return a.length;
});
t("new Array of 2^32 - 1", () => new Array(4294967295).length);
t("Array(n).fill", () => Array(20000000).fill(0).length);
t("Object.defineProperty past the end", () => Object.defineProperty(a, 30000000, { value: 1, writable: true, enumerable: true, configurable: true }).length);
print(a.length, a.join());
t("a gap below the limit", () => {
  const b = [];
  b[1000] = "x";
  return b.length + " " + (999 in b) + " " + b[1000];
});
