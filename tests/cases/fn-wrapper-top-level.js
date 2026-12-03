// A bundle that is one arrow called on the spot is compiled as the top level: the same results,
// and no limit on how many names it declares.
(() => {
  "use strict";
  let a = 1, b = 2;
  var c = a + b;
  function f() { return c * 2; }
  class K { static v = f(); }
  const inner = () => { return a + K.v; };
  console.log(a, b, c, f(), K.v, inner());
  try { later; } catch (e) { console.log(e instanceof ReferenceError); }
  let later = 5;
  console.log(later);
})();
