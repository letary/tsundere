// `__proto__` reads and sets the prototype through Object.prototype's accessor.
class A {}
const a = new A();
print(a.__proto__ === A.prototype, ({}).__proto__ === Object.prototype, "__proto__" in a);
const b = {};
b.__proto__ = A.prototype;
print(b instanceof A, Object.keys(b).length);
