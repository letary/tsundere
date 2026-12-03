// The methods of a string come from String.prototype, read through the string (dot and computed
// access), shared by every string, and callable on the result of another.
const s = "Hello";
print(typeof s.charAt, typeof s.slice, typeof "".toUpperCase, typeof s["trim"], typeof s.missing);
print(s.charAt(1), s.toUpperCase(), s.slice(1, 3), s.indexOf("l"), s.padEnd(7, "!"), s.at(-1));
print(s.trim === String.prototype.trim, "a".split === "b".split, s["toLowerCase"]() + s["repeat"](2));
print(" a-b ".trim().split("-").join("+").toUpperCase().padStart(6, ".").replace(".", "_"));
