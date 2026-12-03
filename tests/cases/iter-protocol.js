// Symbols as values and keys, and the iterator protocol: `for..of`, spread, array patterns over
// objects that implement `[Symbol.iterator]`, and the closing of an iterator left early.

// --- symbols
const s1 = Symbol("one");
const s2 = Symbol("one");
const bare = Symbol();
print(typeof s1, s1 === s1, s1 === s2, s1 == s2, s1.description, bare.description, s1.toString(), bare.toString());
print(String(Symbol.iterator.description), typeof Symbol.iterator, Symbol.iterator === Symbol.iterator, !!s1, s1 ? "truthy" : "falsy");
const keyed = { [s1]: 1, plain: 2 };
keyed[s2] = 3;
print(keyed[s1], keyed[s2], keyed[bare], Object.keys(keyed).join(","), JSON.stringify(keyed), s1 in keyed, bare in keyed);
let n = 0;
for (const k in keyed) n++;
print(n);
delete keyed[s1];
print(keyed[s1], keyed[s2]);
for (const bad of [() => `${s1}`, () => s1 + "", () => +s1, () => s1 + 1, () => s1 < 1, () => new Symbol()]) {
  try {
    bad();
    print("no error");
  } catch (e) {
    print(e instanceof TypeError, e.message);
  }
}
class Tagged {
  [s1]() {
    return "method under a symbol";
  }
}
Tagged[s2] = "static under a symbol";
print(new Tagged()[s1](), Tagged[s2], Tagged.prototype[s1].name);

// --- an object with [Symbol.iterator]
const log = [];
function counter(limit, name) {
  return {
    [Symbol.iterator]() {
      let i = 0;
      return {
        next() {
          i++;
          return i > limit ? { done: true, value: "end" } : { done: false, value: i };
        },
        return(v) {
          log.push(name + ":closed@" + i);
          return {};
        },
      };
    },
  };
}
let sum = 0;
for (const x of counter(5, "a")) sum += x;
print(sum, log.join(" "));
print([...counter(3, "b")].join(","), Math.max(...counter(4, "c")), log.length);
const [p, q] = counter(5, "d");
const [r, ...rest] = counter(4, "e");
print(p, q, r, rest.join(","), log.join(" "));
const [, , , , , past = "default"] = counter(2, "f");
print(past, log.join(" "));

// --- leaving a loop early closes the iterator; the loop's own continue and end do not
log.length = 0;
for (const x of counter(9, "brk")) {
  if (x === 2) continue;
  if (x === 4) break;
}
function find(limit) {
  for (const x of counter(9, "ret")) if (x === limit) return x * 10;
  return -1;
}
print(find(3), find(99), log.join(" "));
log.length = 0;
outer: for (const a of counter(3, "outer")) {
  for (const b of counter(3, "inner")) {
    if (b === 2) continue outer;
    if (a === 3) break outer;
  }
}
print(log.join(" "));
log.length = 0;
try {
  for (const x of counter(9, "thr")) {
    if (x === 2) throw new Error("from the body");
  }
} catch (e) {
  print(e.message, log.join(" "));
}
// What `return` throws on the way out with an exception is dropped; on a `break` it is raised.
const angry = {
  [Symbol.iterator]() {
    return {
      next: () => ({ done: false, value: 1 }),
      return() {
        throw new RangeError("from return");
      },
    };
  },
};
try {
  for (const x of angry) throw new Error("first");
} catch (e) {
  print(e.message);
}
try {
  for (const x of angry) break;
} catch (e) {
  print(e.message);
}
// try / finally inside and around a loop that is left.
log.length = 0;
function nested() {
  try {
    for (const x of counter(9, "fin")) {
      try {
        if (x === 2) return "returned";
      } finally {
        log.push("inner finally " + x);
      }
    }
  } finally {
    log.push("outer finally");
  }
}
print(nested(), log.join(" | "));

// --- errors of the protocol
for (const bad of [
  () => [...{}],
  () => [...123],
  () => {
    for (const x of undefined);
  },
  () => [...{ [Symbol.iterator]: () => 1 }],
  () => [...{ [Symbol.iterator]: () => ({ next: () => 1 }) }],
  () => {
    const [a] = null;
  },
]) {
  try {
    bad();
    print("no error");
  } catch (e) {
    print(e instanceof TypeError);
  }
}
// A step that throws ends the iteration and nothing is closed.
log.length = 0;
const failing = {
  [Symbol.iterator]() {
    let i = 0;
    return {
      next() {
        if (++i === 3) throw new Error("next failed");
        return { done: false, value: i };
      },
      return() {
        log.push("closed");
        return {};
      },
    };
  },
};
try {
  for (const x of failing) log.push(x);
} catch (e) {
  print(e.message, log.join(","));
}

// --- a class that is iterable, an iterator that is its own iterable, a getter for `done`
class Range {
  constructor(from, to) {
    this.from = from;
    this.to = to;
  }
  [Symbol.iterator]() {
    let at = this.from;
    const to = this.to;
    const it = {
      next: () => (at <= to ? { value: at++, done: false } : { value: undefined, done: true }),
      [Symbol.iterator]() {
        return this;
      },
    };
    return it;
  }
}
const range = new Range(1, 4);
const it = range[Symbol.iterator]();
it.next();
print([...range].join(""), [...it].join(""), [...it].length, Array.isArray([...range]));
const lazy = {
  [Symbol.iterator]() {
    let i = 0;
    return {
      next() {
        return {
          get done() {
            return i >= 3;
          },
          get value() {
            return "v" + i++;
          },
        };
      },
    };
  },
};
print([...lazy].join(","));

// --- arrays and strings still iterate, and a replaced array iterator is honoured
print([..."a𝒳b"].length, [...[1, 2, 3]].join(""));
const grown = [1, 2];
let seen = 0;
for (const x of grown) {
  if (seen++ < 3) grown.push(x * 10);
}
print(grown.join(","));
const builtin = Array.prototype[Symbol.iterator];
Array.prototype[Symbol.iterator] = function () {
  let i = this.length;
  return { next: () => (i > 0 ? { done: false, value: this[--i] } : { done: true }) };
};
const backwards = [...[1, 2, 3]].join("");
const [first] = [7, 8, 9];
Array.prototype[Symbol.iterator] = builtin;
print(backwards, first, [...[4, 5]].join(""));
