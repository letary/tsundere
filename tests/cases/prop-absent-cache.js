// A property that nothing on the receiver's chain has is cached as absent (interp/props.rs,
// `ABSENT`): proved by the receiver's shape and the prototype epoch, at a site's own cache and in the
// shared one. Every way the answer can change is seen: the receiver gains it, a prototype gains it
// (a data property, a getter), its prototype is replaced, the property is deleted again; the names a
// kind of receiver answers without its shape (a typed array's `length`, `byteLength`, `byteOffset`,
// `buffer`, a number's text; an array's or a function's `length`; a function's `name` and
// `prototype`) are right on every receiver at a site that cached a miss of them on another.
const mOf = (x) => x.m ?? x;
const xOf = (v) => v.x ?? v[0];
const t = new Float32Array([1, 2, 3]);
const a = [4, 5, 6];
let s = 0;
for (let i = 0; i < 100; i++) s += mOf(t)[0] + xOf(a) + xOf({ x: 7 });
print(s, mOf(t) === t, xOf(a));
Float32Array.prototype.m = "proto m";
print(mOf(t), mOf(new Float32Array(1)), mOf(new Int8Array(1)) instanceof Int8Array);
delete Float32Array.prototype.m;
print(mOf(t) === t);
Object.defineProperty(Object.prototype, "m", { configurable: true, get() { return "getter of " + typeof this; } });
print(mOf(t), mOf(a), mOf({}));
delete Object.prototype.m;
print(mOf(t) === t, mOf(a) === a);
t.m = "own";
print(mOf(t), mOf(new Float32Array(1)) instanceof Float32Array);
Array.prototype.x = "array x";
print(xOf(a), xOf([9]), xOf({ x: 1 }));
delete Array.prototype.x;
print(xOf(a), xOf([9]));
const o = { y: 1 };
const absent = (q) => q.z;
for (let i = 0; i < 10; i++) absent(o);
Object.setPrototypeOf(o, { z: "new proto" });
print(absent(o), absent({}));
const p1 = { z: 3 };
const child = Object.create(p1);
print(absent(child));
delete p1.z;
print(absent(child));
p1.z = 4;
print(absent(child));
// Many shapes at one site: the shared cache.
const poly = (q) => q.w;
const shapes = [{}, { a: 1 }, { b: 1 }, { a: 1, b: 2 }, [], new Uint8Array(2), function () {}, new Map(), { c: 1 }, { d: 1 }];
let n = 0;
for (let i = 0; i < 50; i++) for (const q of shapes) if (poly(q) === undefined) n++;
print(n);
Object.prototype.w = "w everywhere";
print(shapes.map(poly).join("|"));
delete Object.prototype.w;
Function.prototype.w = "fn w";
print(shapes.map(poly).join("|"));
delete Function.prototype.w;
// Names a receiver answers itself, at sites that miss on another first.
const len = (q) => q.length;
const nm = (q) => q.name;
const pr = (q) => typeof q.prototype;
const bl = (q) => q.byteLength;
const bo = (q) => q.byteOffset;
const bf = (q) => q.buffer;
const neg = (q) => q["-1"];
const half = (q) => q["1.5"];
for (let i = 0; i < 5; i++) {
  len({});
  nm({});
  pr({});
  bl({});
  bo({});
  bf({});
  neg({});
  half({});
}
const sub = new Float64Array(8).subarray(2, 5);
print(len(sub), len([1, 2]), len(function (x, y) {}), len("abc"), len({}));
print(nm(function named() {}), nm(class K {}), nm({}), nm(Math.max));
print(pr(function () {}), pr(class {}), pr(() => 1), pr({}), pr(Math.max));
print(bl(sub), bo(sub), bf(sub) instanceof ArrayBuffer, bf(sub).byteLength, bl(new ArrayBuffer(3)), bf({}));
print(neg(sub), neg({ "-1": "minus one" }), half(sub), half({ "1.5": "x" }));
// A dictionary object (more than 64 properties): never cached, always right.
const dict = {};
for (let i = 0; i < 80; i++) dict["k" + i] = i;
const dz = (q) => q.zz;
for (let i = 0; i < 5; i++) dz(dict);
dict.zz = "dict zz";
print(dz(dict));
delete dict.zz;
print(dz(dict));
