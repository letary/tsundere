// toReversed, toSpliced, with: the copying forms. They leave `this` as it is, read missing indices
// as undefined, and make a new array. with(index, value) replaces one element (from the end when
// the index is negative); an index outside is a RangeError that shows the argument.
const show = (v) => JSON.stringify(v);
function check(f) {
  try {
    return show(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
const a = [1, 2, 3, 4];
print(show(a.toReversed()), show(a), a.toReversed() === a, show([].toReversed()), show([1].toReversed()));
const like = { length: 3, 0: "a", 2: "c", toReversed: [].toReversed, toSpliced: [].toSpliced, with: [].with };
print(show(like.toReversed()), show(like.toSpliced(1, 1)), show(like.with(1, "b")), like[1]);
// toSpliced: every combination of missing arguments
function ts(args) {
  const b = [1, 2, 3, 4, 5];
  let r;
  if (args.length === 0) r = b.toSpliced();
  else if (args.length === 1) r = b.toSpliced(args[0]);
  else if (args.length === 2) r = b.toSpliced(args[0], args[1]);
  else if (args.length === 3) r = b.toSpliced(args[0], args[1], args[2]);
  else r = b.toSpliced(args[0], args[1], args[2], args[3]);
  return show(r) + (show(b) === "[1,2,3,4,5]" ? "" : "!");
}
print(ts([]), ts([undefined]), ts([2]), ts([-2]), ts([10]), ts([1, undefined]), ts([1, 2]), ts([1, -1]), ts([1, 1 / 0]));
print(ts([1, 0, "a"]), ts([1, 2, "a", "b"]), ts([0, 5, "x"]), ts([5, 0, "a", "b"]), ts([-1, 1, "z"]));
// with
const w = [10, 20, 30];
print(show(w.with(0, "x")), show(w.with(-1, "y")), show(w.with(1.9, "z")), show(w.with("2", 0)), show(w.with(-0.5, 9)), show(w.with(0 / 0, 9)), show(w));
print(show(w.with(undefined, 1)), show(w.with(null, 1)), show(w.with(true, 1)), show(w.with(0)));
print(check(() => w.with(3, 0)), check(() => w.with(-4, 0)), check(() => w.with(2.5 + 1, 0)), check(() => w.with("7", 0)));
print(check(() => w.with(1 / 0, 0)), check(() => w.with(-1 / 0, 0)), check(() => [].with(0, 1)), check(() => w.with(1e21, 0)));
// `this` undefined
const fns = [[].toReversed, [].toSpliced, [].with];
for (let i = 0; i < fns.length; i++) {
  const f = fns[i];
  print(check(() => f(0)));
}
print([].toReversed.length, [].toSpliced.length, [].with.length);
