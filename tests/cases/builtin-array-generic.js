// The array methods on what is not an array: they follow the spec's steps on any array-like, an
// object with a `length` and indexed properties. The length goes through ToLength; an index the
// object does not have is skipped by forEach, filter and indexOf and joins as empty.
const o = { length: 3, join: [].join, forEach: [].forEach, indexOf: [].indexOf };
o["0"] = "a";
o["1"] = "b";
o["2"] = "c";
print(o.join(), o.join("-"), o.indexOf("b"), o.indexOf("z"));
o.forEach(function (v, i, self) {
  print(v, i, self === o, this.t);
}, { t: "this" });
o.filter = [].filter;
o.slice = [].slice;
o.map = [].map;
print(o.filter((v) => v !== "b"), o.slice(1), o.slice(-1)[0], o.map((v, i) => v + i));
// a missing index
const gaps = { length: 4, forEach: [].forEach, filter: [].filter, indexOf: [].indexOf, join: [].join };
gaps["0"] = 1;
gaps["3"] = 4;
gaps.forEach((v, i) => print("visit", v, i));
print(gaps.filter(() => true), gaps.indexOf(undefined), gaps.join(), gaps.join("+"));
// the length through ToLength
function lengthOf(len) {
  const x = { length: len, join: [].join };
  x["0"] = "x";
  x["1"] = "y";
  return x.join(".");
}
print(lengthOf("2"), lengthOf(-1) === "", lengthOf(1.9), lengthOf(undefined) === "", lengthOf(true), lengthOf(null) === "");
print(lengthOf(0 / 0) === "", lengthOf(-1 / 0) === "", lengthOf(" 2 "), lengthOf("1e0"));
const noLength = { join: [].join, forEach: [].forEach };
noLength["0"] = "never";
print(noLength.join() === "", noLength.forEach(() => print("never")));
// push and pop on a plain object: push sets the elements and the length
const stack = { push: [].push };
print(stack.push(5, 6), stack.length, stack["0"], stack["1"], stack.push(), stack.length);
const empty = { push: [].push };
print(empty.push(), empty.length);
const counted = { length: 2, push: [].push };
print(counted.push("c"), counted.length, counted["2"]);
// an object without the indices joins as separators only
const sparse = { length: 2, join: [].join };
print(sparse.join("|") === "|");
