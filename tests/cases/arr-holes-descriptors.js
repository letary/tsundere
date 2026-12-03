// Holes and the property operations: a hole is no own property.
const a = [1, , 3];
console.log(Object.getOwnPropertyNames(a).join());
console.log(Object.getOwnPropertyDescriptor(a, 1), Reflect.has(a, 1), Reflect.ownKeys(a).length);
console.log(JSON.stringify(Object.getOwnPropertyDescriptor(a, 2)));
Object.defineProperty(a, 1, { value: 2, writable: true, enumerable: true, configurable: true });
console.log(a.join(), Object.keys(a).join());
const b = [];
Object.defineProperty(b, 3, { value: "x", writable: true, enumerable: true, configurable: true });
console.log(b.length, 0 in b, 3 in b, Object.keys(b).join(), JSON.stringify(b));
const c = new Array(3);
console.log(Object.keys(c).length, Object.getOwnPropertyNames(c).join(), JSON.stringify(Object.getOwnPropertyDescriptors(c)));
console.log(Float32Array.from(new Array(2)).join(), Float32Array.of(1, 2).length);
