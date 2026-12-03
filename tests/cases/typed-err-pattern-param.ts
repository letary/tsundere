// @error: a function with typed parameters or result takes plain parameters only
// A typed function with a pattern parameter: its arguments are trusted, so its list is plain.
function f(x: f64, { y }: { y: number }): f64 {
  return x;
}
print(f(1, { y: 2 }));
