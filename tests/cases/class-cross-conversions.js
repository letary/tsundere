// A program's toString / valueOf (on a class or a literal) are what every conversion calls:
// `==`, template literals, `+`, Array.prototype.join, sort's default order, String.prototype's
// methods, Math's functions, parseInt, comparisons.
class Money {
  constructor(cents) {
    this.cents = cents;
  }
  valueOf() {
    return this.cents / 100;
  }
  toString() {
    return `$${(this.cents / 100).toFixed(2)}`;
  }
}
const m = new Money(250);
print(m == 2.5, m == "2.5", m === 2.5, m > 2, m + 1, `${m}`, String(m), m + "");
print([new Money(100), new Money(5)].join(" + "), [m].toString(), "" + [m, m]);

class Name {
  constructor(s) {
    this.s = s;
  }
  toString() {
    return this.s;
  }
}
const names = [new Name("pear"), new Name("apple"), new Name("fig")];
print(names.sort().join(), names.map(String).join());
print("apple pie".startsWith(new Name("apple")), "a-b-c".split(new Name("-")).length, "x".concat(new Name("y")));
print("banana".indexOf(new Name("na")), "banana".replace(new Name("an"), "AN"), "ab".padStart(4, new Name("*")));

const two = { valueOf: () => 2 };
print(Math.max(1, two, 0), Math.pow(two, 3), Math.sqrt({ valueOf: () => 16 }), Math.floor(new Money(199)));
print(parseInt(new Name("42px")), parseFloat(new Name("3.5e1")), Number(new Money(1234)), isNaN(new Name("x")));

// The order of calls: valueOf first for numbers and `==`, toString first for strings.
const log = [];
const both = {
  valueOf() {
    log.push("valueOf");
    return 7;
  },
  toString() {
    log.push("toString");
    return "seven";
  },
};
print(both == 7, `${both}`, both + 1, [both].join(), String(both), log.join());

// Without a usable toString or valueOf, the conversion is a TypeError.
class Opaque {
  toString() {
    return {};
  }
  valueOf() {
    return {};
  }
}
try {
  print(`${new Opaque()}`);
} catch (e) {
  print(e.name, e.message);
}
try {
  print(new Opaque() == 1);
} catch (e) {
  print(e.name, e.message);
}
// The default ones come from Object.prototype.
class Plain {}
print(`${new Plain()}`, new Plain() == "[object Object]", [new Plain()].join());
