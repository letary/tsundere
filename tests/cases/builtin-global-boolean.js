// Boolean called as a function (ToBoolean), and Boolean.prototype's toString / valueOf, found by
// a boolean receiver; a `this` that is not a boolean is a TypeError.
print(Boolean(), Boolean(0), Boolean(-0), Boolean(NaN), Boolean(""), Boolean(null), Boolean(undefined), Boolean(false));
print(Boolean(1), Boolean(-1), Boolean("0"), Boolean("false"), Boolean(" "), Boolean({}), Boolean([]), Boolean(Infinity), Boolean(print));
print(typeof Boolean, Boolean.name, Boolean.length, typeof Boolean(1), Boolean(0, 1), Boolean(1, 0));
print(true.toString(), false.toString(), true.valueOf(), false.valueOf(), typeof true.toString(), (1 < 2).toString().length, true.toString === false.toString);
print(Boolean.prototype.toString === true.toString, true.missing, true.toString.length, true.valueOf.length);
const holder = { toString: true.toString, valueOf: true.valueOf };
const calls = [() => holder.toString(), () => holder.valueOf(), () => { const f = true.toString; return f(); }];
for (let i = 0; i < calls.length; i++) {
  try {
    calls[i]();
  } catch (e) {
    print(e.name, e.message);
  }
}
const flags = [true, false, 1 > 0, "" === ""];
let s = "";
for (let i = 0; i < flags.length; i++) s += flags[i].toString().charAt(0).toUpperCase();
print(s);
