// Wrapper objects: an object around a number, a string or a boolean.
const n = new Number(41), s = new String("ab"), b = new Boolean(false);
console.log(typeof n, typeof s, typeof b, n instanceof Number, s instanceof String, b instanceof Boolean);
console.log(n + 1, s + "c", b ? "truthy" : "falsy", n == 41, n === 41, s == "ab", `${s}`, String(n), Number(s), +new Number("7"));
console.log(n.valueOf(), s.valueOf(), b.valueOf(), n.toFixed(1), s.toUpperCase(), b.toString(), s.length, s.concat("!"));
console.log(JSON.stringify([n.toString(2), new Number(NaN).valueOf(), new String().valueOf(), new Boolean().valueOf(), new Number().valueOf()]));
// ToObject of a primitive.
const on = Object(5), os = Object("xy"), ob = Object(true);
console.log(typeof on, on.valueOf(), on instanceof Number, os.valueOf(), os.length, ob.valueOf(), Object(on) === on);
console.log(Object.getPrototypeOf(on) === Number.prototype, Object.getPrototypeOf(os) === String.prototype);
// A wrapper is an object like any other: properties, identity.
n.extra = 1;
console.log(n.extra, new Number(1) === new Number(1), new Number(1) == 1, Object.keys(n).join());
// The methods refuse what is not theirs.
for (const f of [() => Number.prototype.valueOf.call(s), () => String.prototype.valueOf.call(n), () => Boolean.prototype.valueOf.call({})]) {
  try { f(); } catch (e) { console.log(e.constructor.name); }
}
// A subclass.
class Money extends Number { format() { return "$" + this.toFixed(2); } }
console.log(new Money(3).format(), new Money(3) + 1);
const t = Object.assign(1, { a: 2 });
console.log(typeof t, t.a, t.valueOf());
