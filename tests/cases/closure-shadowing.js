// Shadowing: a parameter shadows an outer variable, an inner block shadows a local, an inner
// function declares the same name; captures resolve to the nearest binding.
let x = 1;
const byParam = (x) => x * 2;
const usesOuter = () => x * 2;
print(byParam(10), usesOuter(), x);
function f(x) {
  const g = () => x;
  {
    let x = 100;
    const h = () => x;
    x++;
    return g() * 1000 + h();
  }
}
print(f(5));
function g() {
  let v = 1;
  const outerRead = () => v;
  function inner() {
    let v = 2;
    return () => v;
  }
  const innerRead = inner();
  v = 3;
  return outerRead() * 10 + innerRead();
}
print(g());
function loopShadow() {
  let i = 100;
  let sum = 0;
  for (let i = 0; i < 3; i++) sum += i;
  const read = () => i;
  return sum * 1000 + read();
}
print(loopShadow());
// a parameter with the same name as a module function
function h(byParam) { return byParam + 1; }
print(h(5), byParam(5));
