// `+` with a string on either side concatenates ToString of the other operand: every
// primitive, objects, arrays (nested, null / undefined elements as empty), and `+` evaluated
// left to right (`1 + 2 + "3"`). `+=` on variables, members and elements. An array that
// contains itself is in str-concat-cycle.js.
const s = "s";
print(s + 1, 1 + s, s + -7, s + 2.5, s + -0, s + 0 / 0, s + 1 / 0, s + -1 / 0);
print(s + 1e21, s + 1e-7, s + 123456789012, s + 0.1 * 3, s + 2147483647, s + -2147483648);
print(s + true, false + s, s + null, null + s, s + undefined, undefined + s, s + "", "" + "");
print(1 + 2 + "3", "1" + 2 + 3, 1 + (2 + "3"), "1" - 1 + "1", "" + 1 + 1);
print(s + {}, {} + s, s + { a: 1 }, s + [], [] + s, s + [1, 2, 3], s + [[1, 2], [3, [4]]]);
print("[" + [1, null, undefined, 2] + "]", "[" + [null] + "]", "[" + [undefined, undefined] + "]");
print([1, "two", true, null, [], {}] + "", [-0, 0.5, 1e21] + "");
// Objects and arrays concatenate even with no string in sight: ToPrimitive gives a string.
print([1] + 1, [] + [], [] + {}, { a: 1 } + 1, [1, 2] + [3], null + [], 1 + [2, 3]);
let acc = "";
acc += "a";
acc += 1;
acc += null;
acc += [2, 3];
acc = acc + true;
print(acc, acc.length);
const o = { t: "x" };
o.t += "y";
o.t = o.t + "z";
o["t"] += 1;
const arr = ["p"];
arr[0] += "q";
arr[0] += arr[0];
print(o.t, arr[0], arr.length);
let n = 5;
n += "";
print(n, typeof n, n + 1);
// The result is a new string each time; the operands are untouched.
const base = "ab";
const longer = base + "cd";
print(base, longer, base.length, longer.length);
