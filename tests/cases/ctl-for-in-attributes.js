// for..in visits enumerable keys only: the builtins' properties are not.
let s = "";
for (const k in new TypeError("m")) s += k + " ";
print("error keys:", s.slice(0, s.length - 1));
s = "";
for (const k in Math) s += k + " ";
print("Math keys:", s.slice(0, s.length - 1));
