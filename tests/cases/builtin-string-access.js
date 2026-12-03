// String.prototype.charAt, at, codePointAt: positions are UTF-16 code units (an astral
// character is two, and a position may split it), converted with ToIntegerOrInfinity; at counts
// from the end when negative. Outside the string: "" (charAt), undefined (at, codePointAt).
const s = "Hello";
const u = "a😀b"; // "a", a surrogate pair, "b": four units
const show = (x) => (x === undefined ? "undef" : typeof x === "string" ? "[" + x + "]" : x);
print(s.charAt(0), s.charAt(4), show(s.charAt(5)), show(s.charAt(-1)), s.charAt(), s.charAt(1.9), s.charAt("2"));
print(show(s.charAt(0 / 0)), show(s.charAt(Infinity)), show(s.charAt(-Infinity)), s.charAt(null), s.charAt(true), s.charAt(-0.9));
print(u.length, u.charAt(1).length, u.charAt(1).charCodeAt(0), u.charAt(2).charCodeAt(0), u.charAt(3), show("".charAt(0)));
// at
print(s.at(0), s.at(-1), s.at(-5), show(s.at(-6)), show(s.at(5)), s.at(), s.at(1.7), s.at(-1.7), s.at("-2"));
print(show(s.at(NaN)), show(s.at(Infinity)), show(s.at(-Infinity)), s.at(null), show("".at(0)), show("".at(-1)));
print(u.at(-1), u.at(-2).charCodeAt(0), u.at(-3).charCodeAt(0), u.at(0), u.at(-4));
// codePointAt: a pair read from its first unit is one code point; from its second, the unit
print(s.codePointAt(0), s.codePointAt(4), show(s.codePointAt(5)), show(s.codePointAt(-1)), s.codePointAt(), s.codePointAt(2.5));
print(u.codePointAt(0), u.codePointAt(1), u.codePointAt(2), u.codePointAt(3), show(u.codePointAt(4)), show("".codePointAt(0)));
print("\ud800".codePointAt(0), "\udc00".codePointAt(0), "\ud800x".codePointAt(0), "\ud800\ud800".codePointAt(0), "x\udc00".codePointAt(1));
print("𐐷".codePointAt(0), "\u{10FFFF}".codePointAt(0), "\u{10FFFF}".length, "\u{FFFF}".codePointAt(0), "é".codePointAt(0));
// on other values: ToString of `this`; undefined and null are TypeErrors
const holder = { charAt: "".charAt, at: "".at, codePointAt: "".codePointAt };
print(holder.charAt(1), holder.at(-1), holder.codePointAt(0));
print("".charAt.length, "".at.length, "".codePointAt.length);
const charAt = "".charAt;
const at = "".at;
const codePointAt = "".codePointAt;
const calls = [() => charAt(0), () => at(0), () => codePointAt(0)];
for (let i = 0; i < calls.length; i++) {
  try {
    calls[i]();
  } catch (e) {
    print(e.name, e.message);
  }
}
const n = { v: 12345, charAt: "".charAt };
print(n.charAt(3), String.prototype.charAt === "".charAt, typeof String.prototype.at);
