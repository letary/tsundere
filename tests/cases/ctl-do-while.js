// do..while: the body runs before the first test, continue goes to the test, break leaves; a
// closure per iteration over a let in the body; the test's effects; a do..while in a finally.
let i = 0;
do {
  i++;
} while (i < 5);
print(i);
let n = 0;
do {
  n++;
} while (false);
print(n);
let s = "";
let k = 0;
do {
  k++;
  if (k === 2) continue;
  if (k === 5) break;
  s += k;
} while (k < 10);
print(s, k);
const fs = [];
let j = 0;
do {
  const c = j * 2;
  fs.push(() => c);
  j++;
} while (j < 3);
print(fs.map((f) => f()).join());
// The test is evaluated after each run of the body, with its effects.
let t = 0;
let runs = 0;
do {
  runs++;
} while (t++ < 3);
print(runs, t);
// A continue that skips everything still runs the test.
let c = 0;
do {
  c++;
  continue;
} while (c < 4);
print(c);
function fin() {
  let r = "";
  try {
    return "ret";
  } finally {
    let x = 0;
    do {
      r += x;
      x++;
    } while (x < 3);
    print("finally ran", r);
  }
}
print(fin());
