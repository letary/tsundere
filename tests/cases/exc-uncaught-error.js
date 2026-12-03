// @uncaught: Uncaught TypeError: Cannot read properties of undefined (reading 'x')
// A VM error that no handler catches, raised deep in frames that hold objects: every frame is
// released on the way out (the stats executors require `0 live`).
function read(o, n) {
  const held = { n: n, list: [o, { n: n }] };
  if (n === 0) return o.missing.x;
  return read(held, n - 1) + held.n;
}
print(read({ v: 1 }, 50));
