// bench/fib.js with declared types: the recursion is a typed function calling itself (`CallT`),
// which compiled code enters directly.
function fib(n: i32): i32 {
  if (n < 2) return n;
  return i32(fib(i32(n - 1)) + fib(i32(n - 2)));
}

function main() {
  return fib(35);
}
