// The string iterator as an object: String.prototype[Symbol.iterator]() by hand, by code point
// (a surrogate pair is one value, a lone surrogate a unit of its own), its prototype chain, its
// next() on what is not a string iterator, and the conversion of a `this` that is no string.
const show = (r) => JSON.stringify(r);
function check(f) {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}

const it = "a𝒳b"[Symbol.iterator]();
print(show(it.next()), it.next().value.length, show(it.next()), show(it.next()), show(it.next()));
print([..."x\ud800y"[Symbol.iterator]()].map((c) => c.length).join(), [..."\udc00\ud800"[Symbol.iterator]()].length, [...""[Symbol.iterator]()].length);
const SIP = Object.getPrototypeOf(it);
const IP = Object.getPrototypeOf(SIP);
print(IP === Object.getPrototypeOf(Object.getPrototypeOf([].values())), SIP !== Object.getPrototypeOf([].values()), it[Symbol.iterator]() === it);
print(Object.prototype.toString.call(it), SIP[Symbol.toStringTag], typeof SIP.next, Object.keys(it).length, Object.getOwnPropertySymbols(it).length);
print(String.prototype[Symbol.iterator].length, String.prototype[Symbol.iterator].name, "".hasOwnProperty(Symbol.iterator), Symbol.iterator in String.prototype);
for (const c of "hé𝒳"[Symbol.iterator]()) print("code point", c, c.length);
const [p, ...q] = "pqr"[Symbol.iterator]();
print(p, q.join(""), Array.from("ab"[Symbol.iterator](), (c, i) => c + i).join());

// --- `this` is converted with ToString: a number, an object with toString
print([...String.prototype[Symbol.iterator].call(123)].join("|"), [...String.prototype[Symbol.iterator].call({ toString: () => "ok" })].join("|"));
print([...String.prototype[Symbol.iterator].call(true)].length, [...String.prototype[Symbol.iterator].call([1, 2])].join("|"));
print(check(() => String.prototype[Symbol.iterator].call(null)), check(() => String.prototype[Symbol.iterator].call(undefined)));
print(check(() => String.prototype[Symbol.iterator].call(Symbol("s"))), check(() => it.next.call({})), check(() => it.next.call("abc")));
print(check(() => it.next.call([].values())).startsWith("TypeError: Method String Iterator.prototype.next called on incompatible receiver"));

// --- a string's own [Symbol.iterator] replaced: for..of follows it
const real = String.prototype[Symbol.iterator];
String.prototype[Symbol.iterator] = function () {
  const s = String(this);
  let i = s.length;
  return { next: () => (i > 0 ? { done: false, value: s[--i] } : { done: true, value: undefined }) };
};
let back = "";
for (const c of "abc") back += c;
print(back, [..."xyz"].join(""), Array.from("12").join(""));
String.prototype[Symbol.iterator] = real;
print([..."xyz"].join(""));
