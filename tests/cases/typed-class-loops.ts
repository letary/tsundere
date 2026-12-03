// Typed loops next to class bodies that do not touch the counter: a method that reads another
// variable, a constructor with its own loop, a switch in a method. The counters stay proven.
class Acc {
  total = 0;
  constructor(seed) {
    for (let k = 0; k < 3; k++) this.total += seed;
  }
  add(v) {
    switch (typeof v) {
      case "number":
        this.total += v;
        break;
      default:
        this.total += 1;
    }
    return this;
  }
}
function run(n: i32): f64 {
  let s: f64 = 0;
  const acc = new Acc(2);
  for (let i: i32 = 0; i < n; i++) {
    acc.add(i).add("x");
    s = s + f64(acc.total);
  }
  return s;
}
print(run(5));
