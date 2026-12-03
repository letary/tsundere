// Writing past the end leaves holes (read as undefined) and extends `length`; `length` can be
// set; an array takes named properties like any object.
const a = [1];
a[3] = 4;
print(a.length, a[1], a[2], a[3]);
const b = [];
b[-1] = 5;
print(b.length, b[-1]);
const c = [1, 2, 3];
c.length = 1;
print(c.length, c[1]);
c.tag = 7;
print(c.tag);
