// A named function expression sees its own name.
const f = function fact(n) { return n <= 1 ? 1 : n * fact(n - 1); };
print(f(5), f(10));
const g = function self() { return self; };
print(g() === g);
