// The gates on values that are not numbers convert them as + and | 0 do.
function half(x: number): f64 {
  return f64(x) / 2;
}
function whole(x: number): i32 {
  return i32(x);
}
print(half("8"), half(true), half(null), whole("12.7"), whole(undefined));
