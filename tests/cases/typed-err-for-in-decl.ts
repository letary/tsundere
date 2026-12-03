// @error: The left-hand side of a 'for...of' statement cannot use a type annotation
// A typed declaration as the head of a for..in (its values are strings).
function f(o: object): f64 {
  let s: f64 = 0;
  for (const k: f64 in o) s = s + k;
  return s;
}
print(f({ a: 1 }));
