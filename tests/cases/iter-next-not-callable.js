// An iterator whose `next` is no function fails at the first step with a TypeError, whatever the
// value (an int32 among them: the VM's own walk of an array keeps its position as one), and is
// not stepped at all when nothing asks for a value.
const values = [5, 0, -1, 1.5, "s", null, undefined, {}];
for (const next of values) {
  try {
    for (const x of { [Symbol.iterator]: () => ({ next }) });
    print("no error");
  } catch (e) {
    print(e.name);
  }
}
for (const next of [7, "x"]) {
  try {
    const [a] = { [Symbol.iterator]: () => ({ next }) };
    print("no error", a);
  } catch (e) {
    print(e.name);
  }
}
let closed = 0;
const [] = { [Symbol.iterator]: () => ({ next: 5, return: () => (closed++, {}) }) };
const [...none] = [];
print(closed, none.length);

// A `next` that is `true`, or any other value that is no function, is a TypeError at the step.
for (const next of [true, false, null, "s", 1.5, {}]) {
  try {
    for (const x of { [Symbol.iterator]: () => ({ next }) });
    print("no error");
  } catch (e) {
    print(e instanceof TypeError);
  }
}
