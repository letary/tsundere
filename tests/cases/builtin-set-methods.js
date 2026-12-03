// The Set methods that take another set-like (ES2025): what they read of the argument and in
// which order, which side they walk, the results' order and class, and their errors.
const show = (s) => (s instanceof Set ? "{" + [...s].join(",") + "}" : String(s));
const a = new Set([1, 2, 3, 4]);
const b = new Set([3, 4, 5]);
print(show(a.union(b)), show(a.intersection(b)), show(a.difference(b)), show(a.symmetricDifference(b)));
print(show(b.union(a)), show(b.intersection(a)), show(b.difference(a)), show(b.symmetricDifference(a)));
print(a.isSubsetOf(b), new Set([3]).isSubsetOf(b), a.isSupersetOf(new Set([1, 4])), a.isSupersetOf(b), a.isDisjointFrom(b), a.isDisjointFrom(new Set([9])));
print(show(a), show(b), a.union(b) !== a, show(new Set().union(new Set())), show(a.intersection(new Set())));

// A Map is set-like (size, has, keys): its keys count.
const m = new Map([[2, "x"], [9, "y"]]);
print(show(a.union(m)), show(a.intersection(m)), a.isDisjointFrom(m), show(a.difference(m)));

// A set-like that logs what is read of it.
function like(values, size = values.length) {
  return {
    get size() {
      print("  size");
      return size;
    },
    get has() {
      print("  get has");
      return (v) => {
        print("  has", v);
        return values.includes(v);
      };
    },
    get keys() {
      print("  get keys");
      return () => {
        print("  keys()");
        let i = 0;
        return {
          next() {
            print("  next");
            return i < values.length ? { value: values[i++], done: false } : { done: true };
          },
          return() {
            print("  return");
            return {};
          },
        };
      };
    },
  };
}
print("intersection, receiver smaller:");
print(show(new Set([1, 2]).intersection(like([2, 3, 4]))));
print("intersection, argument smaller:");
print(show(new Set([1, 2, 3, 4]).intersection(like([4, 1]))));
print("union:");
print(show(new Set([1]).union(like([2, 1]))));
print("difference, receiver smaller:");
print(show(new Set([1, 2]).difference(like([2, 3, 4]))));
print("difference, argument smaller:");
print(show(new Set([1, 2, 3]).difference(like([3]))));
print("symmetricDifference:");
print(show(new Set([1, 2]).symmetricDifference(like([2, 5]))));
print("isSubsetOf, too big:");
print(new Set([1, 2, 3]).isSubsetOf(like([1, 2])));
print("isSubsetOf:");
print(new Set([1, 2]).isSubsetOf(like([2, 1, 0])), new Set([1, 7]).isSubsetOf(like([1, 2, 3])));
print("isSupersetOf, closed early:");
print(new Set([1, 2, 3]).isSupersetOf(like([1, 9, 2])));
print("isDisjointFrom, argument smaller, closed early:");
print(new Set([1, 2, 3, 4]).isDisjointFrom(like([7, 3])));
print("isDisjointFrom, receiver smaller:");
print(new Set([5]).isDisjointFrom(like([1, 2])));

// -0 from the argument's keys is +0 in the result.
const negZero = { size: 1, has: () => false, keys: () => [-0][Symbol.iterator]() };
print(1 / [...new Set().union(negZero)][0], new Set([0]).isSupersetOf(negZero));

// The receiver changed by `has` while it is walked.
const r = new Set([1, 2, 3]);
const changing = {
  size: 10,
  has(v) {
    if (v === 1) {
      r.delete(2);
      r.add(4);
    }
    return true;
  },
  keys() {
    return [][Symbol.iterator]();
  },
};
print(show(r.intersection(changing)), show(r));

// A subclass's receiver gives a plain Set.
class MySet extends Set {}
const u = new MySet([1]).union(new Set([2]));
print(u instanceof MySet, u instanceof Set, Object.getPrototypeOf(u) === Set.prototype);

// Errors: the argument, its size, has and keys, and the receiver.
const attempt = (f) => {
  try {
    print("ok", show(f()));
  } catch (e) {
    print(e.constructor.name + ":", e.message);
  }
};
attempt(() => a.union(5));
attempt(() => a.isSubsetOf(null));
attempt(() => a.union([1, 2]));
attempt(() => a.union({}));
attempt(() => a.union({ size: "x", has() {}, keys() {} }));
attempt(() => a.union({ size: -1, has() {}, keys() {} }));
attempt(() => a.union({ size: -2.5, has() {}, keys() {} }));
attempt(() => a.union({ size: 1, has: 5, keys() {} }));
attempt(() => a.union({ size: 1, has() {}, keys: {} }));
attempt(() => a.union({ size: 1, has() {}, keys: () => 5 }));
attempt(() => a.union({ size: Infinity, has: () => true, keys: () => [7][Symbol.iterator]() }));
attempt(() => a.intersection({ size: Infinity, has: (v) => v > 2, keys() {} }));
attempt(() => Set.prototype.union.call({}, new Set()));
attempt(() => Set.prototype.isSubsetOf.call([], new Set()));
attempt(() => Set.prototype.isSubsetOf.call(new Map(), new Set()));
attempt(() =>
  a.isSubsetOf({
    size: 10,
    has() {
      throw new Error("has threw");
    },
    keys() {},
  }),
);
print(Set.prototype.union.length, Set.prototype.isDisjointFrom.name);
