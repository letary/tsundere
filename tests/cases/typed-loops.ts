// i32 loop counters proven not to overflow: up under `i < n`, down under `i > n`, steps in the
// update or as a statement of the body, near the int32 limits, nested, with break / continue.
function up(n: i32): i32 {
  let c: i32 = 0;
  for (let i: i32 = 0; i < n; i++) c = i32(c + i);
  return c;
}
function down(n: i32): i32 {
  let c: i32 = 0;
  for (let i: i32 = n; i > 0; i--) c = i32(c + i);
  return c;
}
function steps(n: i32): i32 {
  let c: i32 = 0;
  const m: i32 = i32(0 - n);
  for (let i: i32 = 0; i < n; i += 1) c = i32(c + 2);
  for (let j: i32 = n; j > m; j -= 1) c = i32(c + 1);
  return c;
}
print(up(0), up(1), up(100), down(100), down(-5), steps(10));
// the counter stops exactly at INT_MAX / INT_MIN
function top(): f64 {
  let last: i32 = 0;
  let n: i32 = 0;
  for (let i: i32 = 2147483640; i < 2147483647; i++) {
    last = i;
    n = i32(n + 1);
  }
  return (last - 2147483000) * 100 + n;
}
function bottom(): i32 {
  let last: i32 = 0;
  for (let i: i32 = -2147483640; i > -2147483648; i--) last = i;
  return last;
}
print(top(), bottom());
// a while loop with the step as a body statement, and a conjunct test
function whileStep(n: i32): f64 {
  let i: i32 = 0;
  let x: f64 = 1;
  while (i < n && x < 1000) {
    x = x * 1.5;
    i++;
  }
  return x * 1000 + i;
}
print(whileStep(5), whileStep(100));
// nested, with break and continue
function nested(n: i32): i32 {
  let c: i32 = 0;
  for (let i: i32 = 0; i < n; i++) {
    if (i === 3) continue;
    for (let j: i32 = 0; j < n; j++) {
      if (j > i) break;
      c = i32(c + i32(i * j));
    }
    if (c > 1000) break;
  }
  return c;
}
print(nested(5), nested(50));
// a bound that is a parameter, a literal and a local
function bounds(n: i32): i32 {
  const m: i32 = 3;
  let c: i32 = 0;
  for (let i: i32 = 0; i < n; i++) c = i32(c + 1);
  for (let i: i32 = 0; i < 10; i++) c = i32(c + 1);
  for (let i: i32 = 0; i < m; i++) c = i32(c + 1);
  return c;
}
print(bounds(4), bounds(-4));
