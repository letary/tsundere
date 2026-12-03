// ToPrimitive: `valueOf` first for numbers and `+`, `toString` first for strings; a method that
// returns an object is passed over; none that gives a primitive is a TypeError; a method that
// throws stops the operation; both operands of a comparison convert, the left one first.
let log = [];
function both(name, v, s) {
  return {
    valueOf() {
      log.push(name + ".valueOf");
      return v;
    },
    toString() {
      log.push(name + ".toString");
      return s;
    },
  };
}
function flush() {
  const r = log.join(" ");
  log = [];
  return r;
}
const a = both("a", 2, "A");
const b = both("b", 3, "B");
print(a + b, flush());
print(a + "", flush());
print(`${a}`, flush());
print(a * b, a - 1, -a, +a, a / 1, flush());
print(a < b, flush());
print(a > b, flush());
print(b >= a, flush());
print(a | 4, ~a, a << 1, flush());
const k = {};
k[a] = "by key";
print(k.A, flush());
print([a, b].join("-"), flush());
print(a, flush());
print(Math.max(a, b), flush());

// a method that returns an object is passed over for the other one
const onlyStr = {
  valueOf() {
    log.push("valueOf -> object");
    return {};
  },
  toString() {
    return "7";
  },
};
print(onlyStr * 2, onlyStr + 1, flush());
const onlyNum = {
  toString() {
    log.push("toString -> object");
    return [];
  },
  valueOf() {
    return 5;
  },
};
print(`${onlyNum}`, flush());

// neither gives a primitive: a TypeError
const neither = { valueOf() { return {}; }, toString() { return {}; } };
try {
  print(neither + 1);
} catch (e) {
  print(e.name, e.message);
}
try {
  print(`${neither}`);
} catch (e) {
  print(e.name, e.message);
}

// a throwing method stops the operation, and the exception reaches the handler
const thrower = {
  valueOf() {
    throw new RangeError("no value");
  },
};
try {
  print(thrower + 1);
} catch (e) {
  print(e.name, e.message);
}
try {
  print(thrower < 1);
} catch (e) {
  print(e.name, e.message);
}

// a non-callable method is passed over
const notCallable = { valueOf: 5, toString() { return "str"; } };
print(notCallable + "!", notCallable * 1);

// inherited methods, from a class, and an object's own overriding a class's
class Money {
  constructor(cents) {
    this.cents = cents;
  }
  valueOf() {
    return this.cents / 100;
  }
  toString() {
    return "$" + (this.cents / 100);
  }
}
const m = new Money(250);
const own = new Money(100);
own.toString = () => "own";
print(m + 1, `${m}`, m * 2, `${own}`, own + 0, m > 2);

// arrays convert through their elements' conversions
print([a, [b]] + "", flush());

// a template literal converts each substitution before it evaluates the next one
let state = 0;
const bumper = {
  toString() {
    state++;
    return "bump";
  },
};
print(`${bumper}:${state}:${bumper}:${state}`);

// unary minus and increments on an object
const counter = { n: both("n", 4, "four") };
counter.n++;
print(counter.n, flush());
