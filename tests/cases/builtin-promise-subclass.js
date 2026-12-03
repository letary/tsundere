// Promises of other constructors: a subclass's `then`, `finally` and statics make its own
// promises (NewPromiseCapability, the species), the combinators call `this.resolve` (read once)
// and each element's `then`, and close the iterator when that throws.
const log = [];
class P extends Promise {
  constructor(executor) {
    log.push("new P");
    super(executor);
  }
}
const p = P.resolve(1);
print(p instanceof P, p.then(() => {}) instanceof P, p.finally(() => {}) instanceof P);
print(P.reject(0).catch(() => {}) instanceof P, P.all([]) instanceof P, P.race([]) instanceof P);
print(Promise[Symbol.species] === Promise, P[Symbol.species] === P, log.length > 0);

// A species that is not a subclass: `then` makes its promise with it.
class Plain {
  constructor(executor) {
    executor(
      (v) => print("Plain resolved", v),
      (e) => print("Plain rejected", e),
    );
  }
}
const q = Promise.resolve("q");
q.constructor = { [Symbol.species]: Plain };
print(q.then((v) => v + "!") instanceof Plain);

// The capability executor: called once with functions, refused after that.
let calls = 0;
function Twice(executor) {
  calls++;
  executor(undefined, undefined);
  executor(
    () => {},
    () => {},
  );
  try {
    executor(
      () => {},
      () => {},
    );
  } catch (e) {
    print("third call:", e.constructor.name);
  }
}
Promise.resolve.call(Twice, 1);
print("constructed", calls);
try {
  Promise.resolve.call(function NoFunctions(executor) {}, 1);
} catch (e) {
  print("no functions:", e.constructor.name);
}
for (const bad of [undefined, 1, {}, () => {}]) {
  try {
    Promise.all.call(bad, []);
  } catch (e) {
    print("this is", typeof bad, e.constructor.name);
  }
}

// `resolve` is read once, then called for each element with the constructor as `this`.
let reads = 0;
const resolveCalls = [];
class Counting extends Promise {
  static get resolve() {
    reads++;
    return function (v) {
      resolveCalls.push(this === Counting);
      return Promise.resolve(v);
    };
  }
}
Counting.all([1, 2, 3]);
print("resolve read", reads, "called", resolveCalls.join());

// A `resolve` that throws rejects the result and closes the iterator.
const closed = [];
const iterable = {
  [Symbol.iterator]() {
    return {
      next: () => ({ done: false, value: 1 }),
      return() {
        closed.push("return");
        return {};
      },
    };
  },
};
class Throwing extends Promise {
  static resolve() {
    throw new Error("resolve threw");
  }
}
Throwing.all(iterable).catch((e) => print("all rejected:", e.message, closed.join()));
// A `next` that throws closes nothing.
const failing = {
  [Symbol.iterator]() {
    return {
      next() {
        throw new Error("next threw");
      },
      return() {
        closed.push("unexpected");
      },
    };
  },
};
Promise.race(failing).catch((e) => print("race rejected:", e.message, closed.join()));

// The element functions: anonymous, of length 1, no constructors, one call each counts.
let element;
class Capture extends Promise {
  static resolve() {
    return {
      then(onFulfilled) {
        element = onFulfilled;
        onFulfilled("first");
        onFulfilled("second");
      },
    };
  }
}
Capture.all([1]).then((v) => print("all:", JSON.stringify(v)));
print(
  typeof element,
  element.length,
  JSON.stringify(element.name),
  Object.hasOwn(element, "prototype"),
  Object.getPrototypeOf(element) === Function.prototype,
);
try {
  new element();
} catch (e) {
  print("element is no constructor:", e.constructor.name);
}

// The resolving functions of `new Promise`: anonymous, of length 1.
new Promise((resolve, reject) => {
  print("resolving:", resolve.length, reject.length, JSON.stringify(resolve.name), JSON.stringify(reject.name));
});

// allSettled's two functions of one element share their one call; any's reasons.
Promise.allSettled([
  1,
  Promise.reject("no"),
  {
    then(f, r) {
      r("first");
      f("second");
    },
  },
]).then((v) => print("allSettled:", JSON.stringify(v)));
Promise.any([Promise.reject(1), Promise.reject(2)]).catch((e) =>
  print("any:", e.constructor.name, e.message, JSON.stringify(e.errors), Object.keys(e).length),
);
Promise.any([]).catch((e) => print("any of none:", e.constructor.name, JSON.stringify(e.errors)));

// withResolvers, and `try` with a function that throws or returns a value.
const { promise, resolve, reject } = Promise.withResolvers();
print(promise instanceof Promise, typeof resolve, typeof reject);
resolve("resolved by withResolvers");
promise.then((v) => print(v));
Promise.try(
  (a, b) => a + b,
  2,
  3,
).then((v) => print("try:", v));
Promise.try(() => {
  throw new Error("thrown");
}).catch((e) => print("try caught:", e.message));
print(P.try(() => 1) instanceof P, Promise.try.length, Promise.withResolvers.length);

// finally makes what its callback returns a promise of the species, then passes the value on.
let finallyCalls = 0;
class F extends Promise {
  static resolve(v) {
    finallyCalls++;
    return super.resolve(v);
  }
}
F.resolve(5)
  .finally(() => "ignored")
  .then((v) => print("finally passed on", v));
try {
  Promise.prototype.finally.call(1);
} catch (e) {
  print("finally on a number:", e.constructor.name);
}
