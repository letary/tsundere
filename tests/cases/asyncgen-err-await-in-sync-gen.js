// @error: await isn't allowed in non-async function
// A generator that is not async cannot await, even though async generators can.
function* g(p) {
  yield await p;
}
g();
