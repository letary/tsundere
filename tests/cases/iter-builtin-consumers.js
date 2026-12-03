// Builtins that consume an iterable: Array.from and Object.fromEntries take anything with a
// [Symbol.iterator] through the protocol (an array or a string with the realm's own iterator is
// walked directly), close the iterator when a callback or an entry fails, and leave it alone when
// its own next() fails.
function check(f) {
  try {
    return JSON.stringify(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
const log = [];
function source(values, name) {
  return {
    [Symbol.iterator]() {
      let i = 0;
      log.push(name + ":open");
      return {
        next() {
          return i < values.length ? { done: false, value: values[i++] } : { done: true, value: "ignored" };
        },
        return() {
          log.push(name + ":closed@" + i);
          return {};
        },
      };
    },
  };
}

// --- Array.from
print(check(() => Array.from(source([1, 2, 3], "a"))), check(() => Array.from(source(["x"], "b"), (v, i) => v + i)), log.join(" "));
log.length = 0;
print(check(() => Array.from(source([1, 2, 3], "c"), (v) => {
  if (v === 2) throw new RangeError("map at 2");
  return v;
})), log.join(" "));
const self = {
  k: 10,
  map(v) {
    return v * this.k;
  },
};
print(check(() => Array.from(source([1, 2], "d"), self.map, self)), check(() => Array.from([5, 6].entries())), check(() => Array.from(new Array(0).keys())));
print(check(() => Array.from("a😀b")), check(() => Array.from({ length: 2, 0: "p", [Symbol.iterator]: undefined })));
print(check(() => Array.from({ length: 1, 0: "q", [Symbol.iterator]: null })), check(() => Array.from({ [Symbol.iterator]: 1 })));
print(check(() => Array.from({ [Symbol.iterator]: () => 1 })), check(() => Array.from({ [Symbol.iterator]: () => ({ next: () => 7 }) })));
// A `next` that is no function fails at the first step (the message names the value: exc-message-callee).
print(check(() => Array.from({ [Symbol.iterator]: () => ({ next: 5 }) })).startsWith("TypeError"), check(() => Array.from(source([], "e"), 3)), log.join(" "));
// A getter for [Symbol.iterator] runs once; a next() that throws closes nothing.
log.length = 0;
let gets = 0;
const counted = {
  get [Symbol.iterator]() {
    gets++;
    return source([1], "f")[Symbol.iterator];
  },
};
print(check(() => Array.from(counted)), gets, log.join(" "));
log.length = 0;
const failing = {
  [Symbol.iterator]() {
    return {
      next() {
        throw new Error("next failed");
      },
      return() {
        log.push("closed");
        return {};
      },
    };
  },
};
// (V8 closes it in Object.fromEntries, against the spec: not printed.)
print(check(() => Array.from(failing)), log.length);
// What `return` throws while an error leaves is dropped; the first error comes out.
const angry = {
  [Symbol.iterator]() {
    return {
      next: () => ({ done: false, value: 1 }),
      return() {
        throw new Error("from return");
      },
    };
  },
};
print(check(() => Array.from(angry, () => {
  throw new TypeError("from map");
})), check(() => Object.fromEntries(angry)));
// The array's own walk: the length is read at each step; a replaced iterator is called.
const grow = [1, 2];
print(check(() => Array.from(grow, (v) => (grow.length < 4 ? grow.push(v) && v : v))), grow.length);
const real = Array.prototype[Symbol.iterator];
Array.prototype[Symbol.iterator] = function () {
  return source(["replaced"], "g")[Symbol.iterator]();
};
print(check(() => Array.from([1, 2])), check(() => Object.fromEntries([["k", 1]])));
Array.prototype[Symbol.iterator] = real;
print(check(() => Array.from([1, 2])), Array.from.length);

// --- Object.fromEntries
log.length = 0;
print(check(() => Object.fromEntries(source([["a", 1], ["b", 2]], "h"))), check(() => Object.fromEntries([["x", 1]].values())), log.join(" "));
log.length = 0;
print(check(() => Object.fromEntries(source([["a", 1], 5, ["c", 3]], "i"))), log.join(" "));
log.length = 0;
const badEntry = {
  get 0() {
    throw new RangeError("key getter");
  },
};
print(check(() => Object.fromEntries(source([["ok", 1], badEntry], "j"))), log.join(" "));
log.length = 0;
const badKey = { toString: () => { throw new SyntaxError("key conversion"); } };
print(check(() => Object.fromEntries(source([[badKey, 1]], "k"))), log.join(" "));
const sym = Symbol("entry");
const withSym = Object.fromEntries([[sym, "s"], ["n", 1]]);
print(withSym[sym], Object.keys(withSym).join(), Object.getOwnPropertySymbols(withSym).length);
print(check(() => Object.fromEntries({ [Symbol.iterator]: 1 })), check(() => Object.fromEntries({ [Symbol.iterator]: undefined })));
print(check(() => Object.fromEntries("")), check(() => Object.fromEntries("a")), check(() => Object.fromEntries(new Array(0).entries())));
print(check(() => Object.fromEntries(Object.entries({ p: 1, q: 2 }).values())), check(() => Object.fromEntries(Symbol("s"))));
