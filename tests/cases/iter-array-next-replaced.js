// @skip: for..of, spread and array patterns walk an array themselves while its [Symbol.iterator] is the realm's (interp/iter.rs), so a `next` replaced on %ArrayIteratorPrototype% is seen by an iterator object (`arr.values()`) but not by `[...arr]`, which prints "a,b,c" where node prints "<a>,<b>,<c>", all executors
// A `next` replaced on the array iterator's prototype changes every array iteration.
const arr = ["a", "b", "c"];
const AIP = Object.getPrototypeOf([].values());
const realNext = AIP.next;
AIP.next = function () {
  const r = realNext.call(this);
  if (!r.done) r.value = "<" + r.value + ">";
  return r;
};
print([...arr.values()].join(), [...arr].join());
const [first] = arr;
let seen = "";
for (const x of arr) seen += x;
print(first, seen);
AIP.next = realNext;
print([...arr].join());
