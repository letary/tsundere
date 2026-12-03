// The global `Iterator`: an abstract class whose prototype is the one every builtin iterator
// inherits from, its `constructor` and `[Symbol.toStringTag]` accessors, and `Iterator.from`.
function error(f) {
  try {
    f();
    return "no error";
  } catch (e) {
    return e.constructor.name + ": " + e.message;
  }
}
// Where V8's message names source text or differs from this engine's: the error's kind.
function kind(f) {
  try {
    f();
    return "no error";
  } catch (e) {
    return e.constructor.name;
  }
}
const IteratorPrototype = Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]()));
console.log(typeof Iterator, Iterator.length, Iterator.name, Iterator.prototype === IteratorPrototype);
const pd = Object.getOwnPropertyDescriptor(Iterator, "prototype");
console.log(pd.writable, pd.enumerable, pd.configurable);
for (const it of [new Map().keys(), new Set().values(), "x"[Symbol.iterator](), "a".matchAll(/a/g), (function* () {})()]) {
  console.log(it instanceof Iterator, typeof it.map);
}
console.log(error(() => new Iterator()));
console.log(error(() => Iterator()));
console.log(error(() => Reflect.construct(Iterator, [])));

class Sub extends Iterator {
  constructor() {
    super();
    this.i = 0;
  }
  next() {
    return this.i < 3 ? { value: this.i++, done: false } : { done: true };
  }
}
const s = new Sub();
console.log(s instanceof Sub, s instanceof Iterator, Object.getPrototypeOf(Sub.prototype) === Iterator.prototype);
console.log(s.map((x) => x * 2).toArray().join(), [...new Sub()].join());
class Bare extends Iterator {}
console.log(new Bare() instanceof Iterator, typeof Reflect.construct(Iterator, [], Bare));
function F() {}
F.prototype = Object.create(Iterator.prototype);
console.log(Reflect.construct(Iterator, [], F) instanceof F);

// constructor: an accessor that gives Iterator, whose setter defines on the receiver.
const cd = Object.getOwnPropertyDescriptor(Iterator.prototype, "constructor");
console.log(typeof cd.get, typeof cd.set, cd.enumerable, cd.configurable, "value" in cd);
console.log(cd.get.name, cd.set.name, cd.get.length, cd.set.length, cd.get.call(5) === Iterator);
console.log(Iterator.prototype.constructor === Iterator, [].values().constructor === Iterator);
console.log(error(() => cd.set.call(undefined, 1)));
console.log(error(() => cd.set.call(Iterator.prototype, 1)), Iterator.prototype.constructor === Iterator);
const child = Object.create(Iterator.prototype);
child.constructor = 1;
console.log(Object.getOwnPropertyDescriptor(child, "constructor").value, Iterator.prototype.constructor === Iterator);
const own = { constructor: 2 };
cd.set.call(own, 3);
console.log(own.constructor);

// [Symbol.toStringTag]: the same kind of accessor.
const td = Object.getOwnPropertyDescriptor(Iterator.prototype, Symbol.toStringTag);
console.log(typeof td.get, typeof td.set, td.enumerable, td.configurable, td.get.name, td.set.name);
console.log(td.get.call(undefined), Object.prototype.toString.call(Iterator.prototype));
console.log(error(() => td.set.call(true, "x")));
const tagged = Object.create(Iterator.prototype);
tagged[Symbol.toStringTag] = "Mine";
console.log(Object.prototype.toString.call(tagged), String(Iterator.prototype[Symbol.toStringTag]));
console.log(Object.prototype.toString.call(new Bare()));

// Iterator.from: an iterator that inherits from Iterator.prototype as it is, any other wrapped.
const arrIt = [1, 2].values();
console.log(Iterator.from(arrIt) === arrIt, Iterator.from([1, 2]).toArray().join(), Iterator.from("ab").toArray().join());
const plain = { i: 0, next() { return { value: this.i, done: this.i++ > 1 }; } };
const w = Iterator.from(plain);
const wp = Object.getPrototypeOf(w);
console.log(w !== plain, Object.getPrototypeOf(wp) === Iterator.prototype, Object.getOwnPropertyNames(wp).join());
console.log(wp.next.length, wp.return.length, Object.getOwnPropertySymbols(wp).length);
console.log(w.map((x) => x + 1).toArray().join());
console.log(JSON.stringify(w.return()));
const withReturn = { next() { return { value: 1, done: false }; }, return() { return { value: "r", done: true }; } };
console.log(JSON.stringify(Iterator.from(withReturn).return()), JSON.stringify(Iterator.from(withReturn).next()));
// The wrapper hands on what next gives, as it is.
console.log(Iterator.from({ next() { return 5; } }).next());
console.log(kind(() => Iterator.from({ next: 1 }).next()));
console.log(error(() => wp.next.call({})));
console.log(error(() => wp.return.call({})));
console.log(error(() => Iterator.from(5)));
console.log(error(() => Iterator.from(null)));
console.log(kind(() => Iterator.from({ [Symbol.iterator]() { return 1; } })));
console.log(Iterator.from({ [Symbol.iterator]: null, next() { return { done: true }; } }).toArray().length);
console.log(kind(() => Iterator.from({ [Symbol.iterator]: 0 })));
// `next` is read once, when wrapped.
let reads = 0;
const counted = { get next() { reads++; return () => ({ done: true }); } };
const cw = Iterator.from(counted);
cw.next();
cw.next();
console.log(reads, Iterator.from.length, Iterator.from.name);
// A subclass's own iterator comes back as it is.
class Mine extends Iterator {
  next() {
    return { done: true };
  }
}
const m = new Mine();
console.log(Iterator.from(m) === m);
