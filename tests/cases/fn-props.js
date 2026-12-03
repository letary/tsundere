// Functions are objects: properties of their own, `prototype` made on first need with its
// `constructor`, `name` taken from the binding or property an anonymous function is defined into,
// `length` and `name` read-only.
function counter() {
  counter.calls++;
  return counter.calls;
}
counter.calls = 0;
counter();
counter();
print(counter.calls, typeof counter, "calls" in counter);

const add = (a, b) => a + b;
add.label = "sum";
add.label += "!";
print(add(2, 3), add.label, add.name, add.length);

// a property on a function shadows nothing a function has; deleting it leaves none
function f() {}
f.x = 1;
f.y = { z: 2 };
print(f.x, f.y.z, delete f.x, f.x, "x" in f, "y" in f);

// `prototype`: an object made once, whose `constructor` is the function
function P() {}
const p1 = P.prototype;
print(typeof p1, p1 === P.prototype, p1.constructor === P, "prototype" in P);
// arrows and methods have none
const arrow = () => 1;
const obj = { m() { return 2; } };
print(arrow.prototype, obj.m.prototype, "prototype" in arrow);

// names: declarations, expressions, bindings, assignments, properties, methods
const g = function () {};
const h = () => {};
let later;
later = function () {};
const named = function inner() {};
const o = { k: function () {}, l: () => {}, m() {}, 1: function () {} };
print(g.name, h.name, later.name, named.name, o.k.name, o.l.name, o.m.name, o[1].name);
// a function passed on directly has no name; a name already given is kept
const passed = [function () {}].map((x) => x.name);
const kept = named;
print(passed[0] === "", kept.name);

// `length` and `name` are read-only (strict mode): a TypeError
try {
  f.name = "other";
} catch (e) {
  print(e.name, f.name);
}
try {
  add.length = 9;
} catch (e) {
  print(e.name, add.length);
}

// a function holds a function, called as a method of it
function outer() {}
outer.helper = function () {
  return this === outer;
};
print(outer.helper());

// many properties: past the first ones they live in the function's overflow array
function many() {}
for (let i = 0; i < 20; i++) many["p" + i] = i * i;
let sum = 0;
for (let i = 0; i < 20; i++) sum += many["p" + i];
print(sum, many.p19);

// a site that reads a function's property sees each function's own
const fs = [function a() {}, function b() {}];
fs[0].tag = "A";
fs[1].tag = "B";
let tags = "";
for (let i = 0; i < 4; i++) tags += fs[i % 2].tag;
print(tags);
