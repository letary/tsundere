// Array(n) makes an array of length n whose indices are all missing.
const a = new Array(3);
print(a.length, a.indexOf(undefined), a.join("-"));
a[1] = "x";
print(a.length, a.indexOf("x"), a.includes(undefined));
print(Array(2).length);
