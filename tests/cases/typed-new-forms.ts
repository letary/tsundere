// @jit: sumSwitch, countdownOf, scaleDefault, stepsLabelled, nullishTail
// Typed loops next to the new statement and expression forms: the loop's counter is still proven
// (i32 steps without a check) and the function still compiles from its entry until the first
// instruction of a new form, which leaves to the interpreter. A switch, a for..of, a do..while, a
// label, destructuring, a default, `??`, `?.`, spread and `**` around and after typed code.
function sumSwitch(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s = s + i * 0.5;
  let tag = 0;
  switch (n % 3) {
    case 0:
      tag = 100;
      break;
    case 1:
      tag = 200;
      break;
    default:
      tag = 300;
  }
  return s + f64(tag);
}
print(sumSwitch(10), sumSwitch(11), sumSwitch(0));
function countdownOf(n: i32, xs: number[]): f64 {
  let acc: f64 = 1;
  for (let i: i32 = n; i > 0; i--) acc = acc * 1.5;
  let extra = 0;
  for (const x of xs) extra += x;
  const [first = 0, ...rest] = xs;
  return acc + f64(extra) + f64(first) + f64(rest.length);
}
print(countdownOf(4, [1, 2, 3]), countdownOf(0, []));
function scaleDefault(k: f64, n: i32): f64 {
  let t: f64 = 0;
  for (let i: i32 = 0; i < n; i++) t = t + k;
  const scale = (x = 2) => x * 3;
  return t * f64(scale()) + f64(2 ** 3);
}
print(scaleDefault(0.25, 8));
function stepsLabelled(n: i32): i32 {
  let c: i32 = 0;
  for (let i: i32 = 0; i < n; i++) c = i32(c + 2);
  let d = 0;
  outer: for (let a = 0; a < 3; a++) {
    for (let b = 0; b < 3; b++) {
      if (b === 2) continue outer;
      if (a === 2) break outer;
      d++;
    }
  }
  let k = 0;
  do {
    k++;
  } while (k < 3);
  return i32(c + i32(d + k));
}
print(stepsLabelled(5), stepsLabelled(0));
function nullishTail(n: i32, o: { v?: number } | null): f64 {
  let x: f64 = 0.5;
  for (let i: i32 = 0; i < n; i++) x = x * 2;
  const v = o?.v ?? -1;
  const parts = [...[1, 2], v];
  return x + f64(parts.length) + f64(v);
}
print(nullishTail(3, { v: 10 }), nullishTail(3, null), nullishTail(1, {}));
// A loop whose body holds a switch: the counter is still proven.
function inside(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    switch (i % 2) {
      case 0:
        s = s + 1;
        break;
      default:
        s = s + 0.25;
    }
  }
  return s;
}
print(inside(7));
