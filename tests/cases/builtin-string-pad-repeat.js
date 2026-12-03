// padStart / padEnd: up to ToLength(maxLength) units, the filler repeated and cut short, " " by
// default, nothing for an empty filler; repeat: a count that is negative or infinite is a
// RangeError (V8 shows the count as ToNumber made it), and so is a result past the length limit.
const q = (x) => "[" + x + "]";
print(q("5".padStart(3)), q("5".padEnd(3)), "5".padStart(3, "0"), "abc".padStart(10, "123"), "abc".padEnd(10, "123"), "abc".padStart(6, "123"));
print("abc".padStart(2), "abc".padStart(3, "x"), "abc".padStart(-1), "abc".padStart(NaN), "abc".padStart(4, ""), "abc".padEnd(9, ""));
print("x".padStart(4.9, "ab"), "x".padEnd("3", "-"), "x".padStart(3, undefined), "x".padStart(3, null), "x".padEnd(4, 12), "".padStart(3, "z"));
print("ab".padStart(5, "😀").length, "ab".padStart(3, "😀").charCodeAt(0), "ab".padEnd(4, "é日"), q("x".padStart(Infinity, "")), "x".padEnd(-Infinity));
print("".padStart.length, "".padEnd.length, "".repeat.length);
const tooLong = [() => "x".padStart(Infinity, "y"), () => "x".padEnd(9007199254740991), () => "x".padStart(536870889)];
for (let i = 0; i < tooLong.length; i++) {
  try {
    print(tooLong[i]().length);
  } catch (e) {
    print(e.name, e.message);
  }
}
// repeat
print(q("ab".repeat(0)), "ab".repeat(1), "ab".repeat(3), "ab".repeat(2.9), q("ab".repeat(NaN)), q("ab".repeat()), "ab".repeat("2"), "-".repeat(true));
print(q("".repeat(5)), q("".repeat(1e9)), "😀".repeat(2).length, "é".repeat(3), "ab".repeat(-0.5) === "", "x".repeat(null) === "");
print("ab".repeat(1000).length, "abc".repeat(100).slice(-4), "=".repeat(20));
const bad = [-1, -1.5, "-2", -Infinity, Infinity, 1e300];
for (let i = 0; i < bad.length; i++) {
  try {
    print("ab".repeat(bad[i]).length);
  } catch (e) {
    print(e.name, e.message);
  }
}
const more = [() => "".repeat(-1), () => "".repeat(Infinity), () => "abc".repeat(1 << 28), () => "xy".repeat(268435456)];
for (let i = 0; i < more.length; i++) {
  try {
    print(more[i]());
  } catch (e) {
    print(e.name, e.message);
  }
}
const holder = { padStart: "".padStart, repeat: "".repeat };
print(holder.padStart(17, "*"), holder.repeat(2));
try {
  const f = "".repeat;
  f(2);
} catch (e) {
  print(e.name, e.message);
}
