// A string past the length limit is a RangeError, raised before anything is built: `+` and a
// template literal. (The limit is V8's, 2^29 - 24 units; the case builds a 2^28-unit string,
// about 400 MB at the peak.)
let s = "ab";
let doublings = 0;
try {
  for (;;) {
    s = s + s;
    doublings++;
  }
} catch (e) {
  print(e.name, e.message, e instanceof RangeError, doublings > 20, s.length > 100000000);
}
function attempt(f) {
  try {
    f();
    return "no error";
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
print(attempt(() => `${s}${s}`));
print(attempt(() => `${s}-${s}`));
// the long string is still usable
print(s.length === 268435456, s[0], s[s.length - 1]);
