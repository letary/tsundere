// An error whose message is the error itself.
const e = new Error("x");
e.message = e;
try {
  print("" + e);
} catch (x) {
  print(x.name);
}
