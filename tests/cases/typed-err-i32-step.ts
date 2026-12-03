// @error: is an i32 and this step can overflow
// ++ on an i32 that is not a proven loop counter (a <= test is not a proof).
function f(n: i32): i32 {
  let c: i32 = 0;
  for (let i: i32 = 0; i <= n; i++) c = i32(c + 1);
  return c;
}
