// Object.groupBy(items, callbackfn): an object without a prototype whose property for each key
// callbackfn(item, index) gives (ToPropertyKey: strings, symbols) holds the array of those items.
// The items are iterated (closed when the callback throws); the keys come in first-seen order,
// integer keys ascending as in any object.
function check(f) {
  try {
    return JSON.stringify(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
const parity = Object.groupBy([1, 2, 3, 4, 5], (x) => (x % 2 ? "odd" : "even"));
print(JSON.stringify(parity), Object.getPrototypeOf(parity), Object.keys(parity).join(), Array.isArray(parity.odd));
print(check(() => Object.groupBy("abca", (c, i) => c + (i % 2))), check(() => Object.groupBy([3, 1, 2, 1], (x) => x)), check(() => Object.groupBy([], (x) => x)));
const s = Symbol("g");
const bySym = Object.groupBy([1, 2], () => s);
print(bySym[s].join(), Object.keys(bySym).length, Object.getOwnPropertySymbols(bySym).length);
print(check(() => Object.groupBy([1, 2].values(), (x, i) => `${x}@${i}`)), check(() => Object.groupBy([0, -0, 1], (x) => x)));
print(check(() => Object.groupBy(["a"], () => "__proto__")), check(() => Object.groupBy([1], () => ({ toString: () => "converted" }))));
print("toString" in parity, "hasOwnProperty" in parity, check(() => `${parity}`).startsWith("TypeError"));
print(check(() => Object.groupBy(null, (x) => x)), check(() => Object.groupBy(undefined, (x) => x)), check(() => Object.groupBy([1], 5)));
print(check(() => Object.groupBy([1])), check(() => Object.groupBy(5, (x) => x)), check(() => Object.groupBy({}, (x) => x)));
print(Object.groupBy.length, Object.groupBy.name);
const log = [];
const closing = {
  [Symbol.iterator]() {
    let i = 0;
    return {
      next: () => ({ done: false, value: i++ }),
      return() {
        log.push("closed at " + i);
        return {};
      },
    };
  },
};
print(check(() => Object.groupBy(closing, (x) => {
  if (x === 3) throw new RangeError("stop at 3");
  return x;
})), log.join());
