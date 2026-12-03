// `arguments`: what was passed, whatever the parameters are; in arrows the enclosing function's;
// not aliased to the parameters (a module is strict code).
function count() {
  return arguments.length;
}
print(count(), count(1), count(1, 2, 3), count(undefined, undefined));
function sum(a, b) {
  let s = 0;
  for (let i = 0; i < arguments.length; i++) s += arguments[i];
  return [a, b, s].join(",");
}
print(sum(), sum(1), sum(1, 2), sum(1, 2, 3, 4), sum.length, count.length);
function defaults(a, b = a * 2, ...rest) {
  return [a, b, rest.length, arguments.length, arguments[1]].join(",");
}
print(defaults(1), defaults(1, undefined, 3), defaults(1, 5, 6, 7), defaults.length);
function patterns({ x }, [y, z] = [8, 9]) {
  return [x, y, z, arguments.length].join(",");
}
print(patterns({ x: 1 }), patterns({ x: 1 }, [2, 3]), patterns.length);
function strict(a) {
  a = 10;
  arguments[0] = 20;
  return [a, arguments[0]].join(",");
}
print(strict(1));
function forwards() {
  return Math.max.apply(null, arguments) + [...arguments].length + Array.prototype.slice.call(arguments, 1).join("");
}
print(forwards(3, 9, 4));
function inArrow() {
  const f = () => arguments.length + (() => arguments[0])();
  return f();
}
print(inArrow(5, 6, 7));
function nested() {
  function inner() {
    return arguments.length;
  }
  return [arguments.length, inner(1), inner()].join(",");
}
print(nested("a", "b"));
class K {
  constructor() {
    this.n = arguments.length;
  }
  m() {
    return arguments[arguments.length - 1];
  }
  static s(a, b) {
    return typeof arguments + arguments.length;
  }
}
print(new K(1, 2).n, new K().m(7, 8, 9), K.s(1));
function* gen() {
  for (const a of arguments) yield a * 2;
}
print([...gen(1, 2, 3)].join(","));
const obj = {
  method(a) {
    var a;
    function a2() {}
    return a + ":" + arguments.length;
  },
};
print(obj.method("v", 1));
function closes(a, b) {
  return () => a + b + arguments.length;
}
print(closes(1, 2)(), closes(1, 2, 3, 4)());
