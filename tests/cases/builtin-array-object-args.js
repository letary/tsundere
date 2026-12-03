// Positions and lengths that are objects go through ToPrimitive: an array of one number is that
// number, an object with valueOf gives its result. The message of with() shows the argument.
const show = (v) => JSON.stringify(v);
function check(f) {
  try {
    return show(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
const a = [10, 20, 30];
print(a.at([1]), a.includes(10, [1]), a.lastIndexOf(30, [1]), show(a.slice([1])), show(a.toSpliced([1], [1])));
print(check(() => a.with([5], 0)), show(a.with([1], 0)), show([3, 1, 2].sort((x, y) => [x - y])));
print(show(a.fill(0, { valueOf: () => 2 })), show(Array.from({ length: { valueOf: () => 2 } })));
