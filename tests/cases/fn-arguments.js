// Missing arguments are undefined; extra arguments are ignored and never leak into locals.
function first(a, b) { return a; }
function second(a, b) { return b; }
function both(a, b) { return b === undefined ? -1 : a + b; }
print(first(), second(1), first(1, 2, 3), second(1, 2, 3), both(1), both(1, 2), both(1, 2, 3));
// a declared-but-unassigned local reads undefined even when extra arguments sit in its register
function local(a) {
  let x;
  let y;
  if (a !== undefined && a > 5) x = a;
  return x === undefined && y === undefined;
}
print(local(1), local(1, 2, 3, 4), local(9, 2, 3), local());
function counts(a, b, c) {
  let n = 0;
  if (a !== undefined) n++;
  if (b !== undefined) n++;
  if (c !== undefined) n++;
  return n;
}
print(counts(), counts(1), counts(1, 2), counts(1, 2, 3), counts(1, 2, 3, 4, 5), counts(undefined, 2));
// a missing argument then assigned in the body
function defaulted(a, b) {
  if (b === undefined) b = 10;
  return a * b;
}
print(defaulted(3), defaulted(3, 2));
// a function with no parameters called with many, a loop of calls with shrinking argument lists
function none() {
  let s = 0;
  for (let i = 0; i < 3; i++) s += i;
  return s;
}
print(none(7, 8, 9, 10, 11, 12, 13, 14));
let acc = 0;
for (let i = 0; i < 5; i++) {
  acc = acc * 10 + counts(1, 2, 3);
  acc = acc * 10 + counts(1);
}
print(acc);
// let without an initialiser in a loop body is fresh (undefined) on every iteration
function fresh() {
  let seen = 0;
  for (let i = 0; i < 4; i++) {
    let v;
    if (v === undefined) seen++;
    v = i;
  }
  return seen;
}
print(fresh());
