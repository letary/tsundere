// The array iterator as an object: values() (which is [Symbol.iterator]), keys(), entries(),
// called by hand and iterated through the protocol; its prototype chain, its next() on what is
// not an array iterator, array-likes, an array that grows or shrinks while it is iterated.
const show = (r) => JSON.stringify(r);
function check(f) {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}

const arr = ["a", "b", "c"];
const it = arr[Symbol.iterator]();
print(show(it.next()), show(it.next()), show(it.next()), show(it.next()), show(it.next()));
print([...arr.keys()].join(), [...arr.values()].join(), show([...arr.entries()]), [...[].entries()].length);
for (const [i, v] of arr.entries()) print("entry", i, v);
let n = 0;
for (const k of arr.keys()) n += k;
print(n, Array.from(arr.entries()).length, Math.max(...[3, 9, 4].values()));
const [first, , third = "none", fourth = "none"] = arr.values();
print(first, third, fourth);

// --- one prototype chain for every kind; the iterator is its own iterable
const AIP = Object.getPrototypeOf(it);
const IP = Object.getPrototypeOf(AIP);
print(AIP === Object.getPrototypeOf(arr.keys()), AIP === Object.getPrototypeOf(arr.entries()), Object.getPrototypeOf(IP) === Object.prototype);
print(it[Symbol.iterator]() === it, IP[Symbol.iterator] === AIP[Symbol.iterator], Object.hasOwn(AIP, "next"), Object.hasOwn(it, "next"));
print(Object.prototype.toString.call(it), String(it), `${arr.keys()}`, AIP[Symbol.toStringTag], Object.prototype.toString.call(IP));
print(Array.prototype[Symbol.iterator] === Array.prototype.values, Array.prototype.keys.name, Array.prototype.entries.length);
print(typeof AIP.next, Object.keys(AIP).length, Object.getOwnPropertySymbols(AIP).map(String).join(), it instanceof Object);

// --- done stays done; the length is read at each step
const grow = [1, 2];
const g = grow.values();
const got = [];
for (const v of g) {
  got.push(v);
  if (grow.length < 4) grow.push(v * 10);
}
print(got.join(), show(g.next()), grow.length);
const shrink = [1, 2, 3, 4];
const s = shrink.values();
print(s.next().value, shrink.pop(), shrink.pop(), s.next().value, show(s.next()), shrink.push(9), show(s.next()));
const half = [1, 2, 3].values();
half.next();
print([...half].join(), [...half].length);

// --- array-likes and primitives through call
const like = { length: 2, 0: "x", 1: "y", 2: "past" };
print([...Array.prototype.values.call(like)].join(), show([...Array.prototype.entries.call(like)]), [...Array.prototype.keys.call("ab")].join());
print([...Array.prototype.values.call("hi")].join("|"), [...Array.prototype.values.call(5)].length, [...Array.prototype[Symbol.iterator].call({})].length);

// --- errors
print(check(() => Array.prototype.values.call(null)), check(() => Array.prototype.keys.call(undefined)));
print(check(() => Array.prototype.entries.call()), check(() => it.next.call({})), check(() => it.next.call(5)));
const thrower = {
  length: 3,
  get 1() {
    throw new RangeError("element 1");
  },
};
const ti = Array.prototype.values.call(thrower);
print(show(ti.next()), check(() => ti.next()));

