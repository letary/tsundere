// new on a function creates an object whose prototype is the function's `prototype`.
function F(x) {
  this.x = x;
}
const o = new F(3);
print(o.x, o instanceof F);
