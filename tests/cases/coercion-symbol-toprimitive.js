// ToPrimitive consults [Symbol.toPrimitive] before valueOf / toString: called with the hint
// ("default" for + and ==, "number", "string"), on the object as `this`; its result must be a
// primitive. Undefined or null there is no method; anything else that cannot be called is a
// TypeError.
function check(f) {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
const hints = [];
const o = {
  [Symbol.toPrimitive](hint) {
    hints.push(hint);
    return hint === "number" ? 42 : "str";
  },
  valueOf() {
    hints.push("valueOf!");
    return 0;
  },
  toString() {
    hints.push("toString!");
    return "ts";
  },
};
print([o + "", `${o}`, +o, o * 2, o - 1, o < 50, String(o), o == "str", [o].join(), Number(o), isNaN(o), -o, o % 5].join("|"));
print(hints.join());
hints.length = 0;
print([Math.max(o, 1), "a".padEnd(o).length, parseInt(o), JSON.stringify({ [o]: 1 }), ({ str: "key" })[o], o in { str: 1 }].join("|"), hints.join());
print([1, 2, 3].indexOf(1, o), "abc".charAt({ [Symbol.toPrimitive]: () => 1 }), [10, 20].at({ [Symbol.toPrimitive]: () => -1 }));

// --- on a class, inherited, through a getter; `this` is the object
class Money {
  constructor(amount) {
    this.amount = amount;
  }
  [Symbol.toPrimitive](hint) {
    return hint === "string" ? `$${this.amount}` : this.amount;
  }
}
class Euro extends Money {}
const m = new Euro(5);
print(`${m}`, m + 1, m * 2, m > 4, String([m, new Money(7)]), m == 5);
const viaGetter = {
  get [Symbol.toPrimitive]() {
    hints.push("get");
    return () => "from getter";
  },
};
hints.length = 0;
print(viaGetter + "", `${viaGetter}`, hints.join());

// --- absent: undefined and null fall back to valueOf / toString
print(check(() => ({ [Symbol.toPrimitive]: undefined, valueOf: () => 3 }) + 1), check(() => `${{ [Symbol.toPrimitive]: null, toString: () => "plain" }}`));
// --- errors
print(check(() => ({ [Symbol.toPrimitive]: 1 }) + ""), check(() => ({ [Symbol.toPrimitive]: {} }) + ""), check(() => ({ [Symbol.toPrimitive]: "abc" }) * 1));
print(check(() => ({ [Symbol.toPrimitive]: true }) + ""), check(() => ({ [Symbol.toPrimitive]: Symbol("q") }) + ""), check(() => ({ [Symbol.toPrimitive]: [1] }) + ""));
print(check(() => ({ [Symbol.toPrimitive]: () => ({}) }) + ""), check(() => ({ [Symbol.toPrimitive]: () => [] }) * 2), check(() => `${{ [Symbol.toPrimitive]: () => Math.max }}`));
print(check(() => ({ [Symbol.toPrimitive]() { throw new RangeError("from the method"); } }) + 1));
// A symbol result is a primitive: + with a string then fails on it, String() of the object too.
const symResult = { [Symbol.toPrimitive]: () => Symbol("r") };
print(check(() => symResult + ""), check(() => String(symResult)), check(() => +symResult), typeof Object.keys({ [symResult]: 1 })[0]);
// As a property key an object converts with the hint "string", and a symbol it gives is the key.
const theKey = Symbol("key");
const toKey = { [Symbol.toPrimitive]: (hint) => (hint === "string" ? theKey : 0) };
const keyed = { [toKey]: "by symbol" };
keyed[toKey] += "!";
print(keyed[theKey], toKey in keyed, keyed.hasOwnProperty(toKey), Object.hasOwn(keyed, toKey), Object.getOwnPropertySymbols(keyed).length);
print(delete keyed[toKey], theKey in keyed, Object.fromEntries([[toKey, 1]])[theKey], ({ [toKey]: 2 }).propertyIsEnumerable(toKey));
class WithKey {
  [toKey]() {
    return "method";
  }
}
print(new WithKey()[theKey](), ({ ...{ [toKey]: 3 } })[theKey]);
// The result is used as it is: undefined, null and booleans are primitives too.
print(({ [Symbol.toPrimitive]: () => undefined }) + "", ({ [Symbol.toPrimitive]: () => null }) * 3, ({ [Symbol.toPrimitive]: () => true }) + 1);
// Objects without one still convert as before.
print({} + "", [1, 2] + "", { valueOf: () => 9 } * 1, `${{ toString: () => "t" }}`);
