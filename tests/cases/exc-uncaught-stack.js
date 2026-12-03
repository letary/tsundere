// @uncaught: Uncaught RangeError: Maximum call stack size exceeded
// A deep recursion with no handler: the exception unwinds every frame to the host.
function down(o) {
  return down({ prev: o, list: [o] }) + 1;
}
down(null);
