// An error carries its stack trace as a string.
print(typeof new Error("x").stack);
try {
  null.x;
} catch (e) {
  print(typeof e.stack);
}
