// substring (clamped, in either order), substr (Annex B: a start from the end, then a length),
// concat (ToString of each argument), and the trims (every WhiteSpace and LineTerminator).
const s = "Hello, world";
const q = (x) => "[" + x + "]";
print(s.substring(0, 5), s.substring(7), s.substring(5, 0), s.substring(-3, 2), s.substring(3, -3), s.substring(4, 4) === "");
print(s.substring(NaN, 3), s.substring(2, NaN), q(s.substring(Infinity)), q(s.substring(-Infinity, -1)), s.substring(1.9, 3.9), s.substring("2", "4"));
print(s.substring(), s.substring(undefined, 4), s.substring(null, 2), q(s.substring(100, 200)), s.substring(0, 100), q("".substring(1, 2)));
print("a😀b".substring(1, 2).length, "a😀b".substring(1, 3) === "😀", "a😀b".substring(2).charCodeAt(0));
// substr
print(s.substr(0, 5), s.substr(7), s.substr(-5), s.substr(-5, 2), s.substr(3, 0) === "", s.substr(3, -1) === "", s.substr(-100, 3));
print(s.substr(NaN, 2), s.substr(2, NaN) === "", s.substr(Infinity) === "", s.substr(-Infinity, 2), s.substr(1.5, 2.5), s.substr("1", "3"));
print(s.substr(), s.substr(undefined, 3), s.substr(5, Infinity), q(s.substr(12)), q(s.substr(11)), q("".substr(0, 1)), s.substr(0, -Infinity) === "");
// concat
print(s.concat(), "a".concat("b", "c"), "".concat(1, 2), "x".concat(null, undefined, true), "a".concat([1, 2], [3]), "".concat("") === "");
print("é".concat("日", "😀").length, "n=".concat(0.5, -0, 1e21));
// trims
const ws = "\t\n\v\f\r          　﻿";
print(q((ws + "x y" + ws).trim()), q((ws + "x y" + ws).trimStart().slice(0, 3)), q((ws + "x y" + ws).trimEnd().slice(-3)));
print((ws + "x" + ws).trimStart().length, (ws + "x" + ws).trimEnd().length, ws.trim() === "", "".trim() === "", "abc".trim());
print(q("​x​".trim()), "᠎x᠎".trim().length, q("  a b  ".trim()), q("  a  ".trimStart()), q("  a  ".trimEnd()));
print("".substring.length, "".substr.length, "".concat.length, "".trim.length, "".trimStart.length, "".trimEnd.length);
const holder = { trim: "".trim, substring: "".substring, substr: "".substr, concat: "".concat };
print(holder.trim(), holder.substring(1, 7), holder.substr(-7, 6), holder.concat("!"));
const trim = "".trim;
const substr = "".substr;
const concat = "".concat;
const calls = [() => trim(), () => substr(0), () => concat("a")];
for (let i = 0; i < calls.length; i++) {
  try {
    calls[i]();
  } catch (e) {
    print(e.name, e.message);
  }
}
