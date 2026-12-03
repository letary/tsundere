// var: function-scoped and hoisted (readable as undefined before its statement, also from a
// function called earlier), redeclarable, one binding for the whole function (blocks and loops
// share it), closures over a var in a loop all see its last value, a var with the name of a
// parameter is the parameter, a var and a function declaration of one name, module-level vars,
// var in for, for..in and for..of heads, and in a try / switch / labelled statement.
print(typeof early, early);
var early = "now set";
print(early);
function readsLater() {
  return typeof modLater + " " + modLater;
}
print(readsLater());
var modLater = 1;
print(readsLater());
function scoping() {
  var out = [];
  out.push(typeof inner);
  {
    var inner = "block";
  }
  out.push(inner);
  if (true) {
    var inIf = "if";
  }
  out.push(inIf);
  for (var i = 0; i < 2; i++) {
    var inLoop = i;
  }
  out.push(i, inLoop);
  var inner = "redeclared";
  var inner;
  out.push(inner);
  return out.join();
}
print(scoping());
function closures() {
  var fs = [];
  for (var i = 0; i < 3; i++) fs.push(() => i);
  var gs = [];
  for (let j = 0; j < 3; j++) gs.push(() => j);
  return fs.map((f) => f()).join() + " / " + gs.map((g) => g()).join();
}
print(closures());
function param(a) {
  var a;
  var b = a;
  var a = a + 1;
  return a + " " + b;
}
print(param(1));
function fnAndVar() {
  var f;
  function f() {
    return "fn";
  }
  var g = f();
  return g;
}
print(fnAndVar());
function heads() {
  var s = "";
  for (var k in { a: 1, b: 2 }) s += k;
  for (var v of [1, 2]) s += v;
  return s + " " + k + v;
}
print(heads());
function places(x) {
  try {
    var t = "try";
  } finally {
    var f = "finally";
  }
  switch (x) {
    case 1:
      var sw = "case";
  }
  lbl: {
    var l = "labelled";
    break lbl;
  }
  return [t, f, sw, l].join();
}
print(places(1), places(2));
// A var read by a closure before the var statement runs sees undefined, then the value.
function laterCapture() {
  const get = () => v;
  const before = get();
  var v = "set";
  return before + " " + get();
}
print(laterCapture());
// The register of an uninitialised var holds undefined even after other code used it.
function stale(n) {
  for (let i = 0; i < n; i++) {
    const tmp = { i };
  }
  if (n > 100) {
    var never = 1;
  }
  return never;
}
print(stale(5));
