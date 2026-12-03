// Number.prototype.toString(radix): ToString for 10 or no radix; another radix from 2 to 36 gives
// V8's digits, fractions included (as many as the double's precision supports, the last rounded
// to even), and zeros for the integer digits past 2^53. A radix outside 2..36 is a RangeError.
const xs = [0, -0, 1, -1, 255, -255, 0.5, 0.1, 0.2, 1 / 3, -2 / 3, 123.456, 1e21, Math.pow(2, 53), Math.pow(2, 60), 1e300, 5e-324, 0.000001, 3.14159, 4294967295.5];
const radices = [2, 3, 7, 8, 16, 32, 36];
for (let i = 0; i < xs.length; i++) {
  let line = String(xs[i]);
  for (let k = 0; k < radices.length; k++) line += " " + xs[i].toString(radices[k]);
  print(line);
}
print((255).toString(), (255).toString(10), (255).toString(undefined), (255).toString(16.9), (255).toString("2"), (35).toString(36), (36).toString(36));
print((NaN).toString(2), (Infinity).toString(16), (-Infinity).toString(36), (-0).toString(2), (0.5).toString(2), (-0.5).toString(3));
print((1e-7).toString(2).length, (Number.MAX_VALUE).toString(2).length, (Number.MAX_VALUE).toString(36), (Math.pow(2, 1023)).toString(32).length);
print((0.1).toString(3), (0.3).toString(5), (12.375).toString(8), (-12.375).toString(16), (1.1).toString(36), (100.0001).toString(7));
const bad = [0, 1, 37, -2, Infinity, NaN, null];
for (let i = 0; i < bad.length; i++) {
  try {
    print((10).toString(bad[i]));
  } catch (e) {
    print(e.name, e.message);
  }
}
const holder = { toString: (1).toString };
try {
  print(holder.toString(2));
} catch (e) {
  print(e.name, e.message);
}
// a hex dump: bytes as two hex digits, 8 to a line, with the printable characters beside them
const text = "Hello, rts! 0123\tend";
let line = "";
let chars = "";
for (let i = 0; i < text.length; i++) {
  const c = text.charCodeAt(i);
  line += c.toString(16).padStart(2, "0") + " ";
  chars += c >= 32 && c < 127 ? text.charAt(i) : ".";
  if (i % 8 === 7 || i === text.length - 1) {
    print((i - (i % 8)).toString(16).padStart(4, "0") + ": " + line.padEnd(24) + chars);
    line = "";
    chars = "";
  }
}
print((3735928559).toString(16).toUpperCase(), (-1 >>> 0).toString(2).length, (0xff).toString(2).padStart(16, "0"), parseInt("deadbeef", 16).toString(36));
