// @env: TSUN_INLINE_OWN=1
// What an inlined body raises is the call's (docs/language.md, "Inlined calls"): the message, a
// `catch` of the caller around it, a `finally`; a body that returns from inside a loop; missing
// arguments read as undefined; arguments with effects in their order; a body that writes its
// parameter; a recursive method (never inlined into itself) and two that call each other.
class Acct {
  constructor(balance) {
    this.balance = balance;
  }
  take(n) {
    if (n > this.balance) throw new RangeError("only " + this.balance + " left");
    this.balance -= n;
    return this.balance;
  }
  deep() {
    return this.missing.field;
  }
  find(xs, want) {
    for (let i = 0; i < xs.length; i++) if (xs[i] === want) return i;
    return -1;
  }
  three(a, b, c) {
    return [a, b, c].join("|");
  }
  bump(n) {
    n = n + 1;
    return n;
  }
  fact(n) {
    return n <= 1 ? 1 : n * this.fact(n - 1);
  }
  even(n) {
    return n === 0 ? true : this.odd(n - 1);
  }
  odd(n) {
    return n === 0 ? false : this.even(n - 1);
  }
}

const a = new Acct(10);
const out = [];
for (let i = 0; i < 5; i++) {
  try {
    out.push(a.take(3));
  } catch (e) {
    out.push(e.name + ": " + e.message);
  } finally {
    out.push("f" + i);
  }
}
print(out.join(" "));
try {
  a.deep();
} catch (e) {
  print(e.constructor.name, e.message);
}
function uncaught() {
  return a.take(100);
}
try {
  uncaught();
} catch (e) {
  print("caught outside:", e.message);
}

print(a.find([5, 6, 7], 6), a.find([5, 6, 7], 9), a.find([], 1));
print(a.three(1), a.three(1, 2), a.three(), a.three(1, 2, 3));
const order = [];
const step = (x) => (order.push(x), x);
print(a.three(step("x"), step("y"), step("z")), order.join(""));
let n = 4;
print(a.bump(n), n);
print(a.fact(10), a.even(10), a.odd(7));
