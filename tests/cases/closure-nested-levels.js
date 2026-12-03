// Captures across two and three levels: the innermost function reads and writes variables of
// each enclosing function, through a middle function that does not use them itself.
function level1() {
  let a = 1;
  function level2() {
    let b = 10;
    function level3() {
      a += 1;
      b += 1;
      return a * 100 + b;
    }
    return level3;
  }
  const f = level2();
  const g = level2();
  const r1 = f();
  const r2 = f();
  const r3 = g();
  return [r1, r2, r3, a];
}
const r = level1();
print(r[0], r[1], r[2], r[3]);
// the middle function captures nothing itself but must pass the cell through
function outer(x) {
  let y = x * 2;
  return () => () => () => {
    y++;
    return x + y;
  };
}
const deep = outer(5)()();
print(deep(), deep(), outer(1)()()());
// two closures at different depths sharing one variable
function shared() {
  let v = 0;
  const top = () => v;
  const mid = () => {
    const low = () => {
      v += 5;
    };
    low();
    low();
  };
  mid();
  return top();
}
print(shared());
// a variable of the middle level captured by the innermost, the outer one shadowed in between
function shadow() {
  let n = 1;
  function mid() {
    let n = 50;
    return () => n++;
  }
  const f = mid();
  f();
  return n * 1000 + f();
}
print(shadow());
