// One property site sees objects of different shapes (the cache holds one shape and re-caches
// on every miss): reads, writes, the slot moving between shapes, own vs prototype hits.
function getX(o) { return o.x; }
function setX(o, v) { o.x = v; }
const shapes = [
  { x: 1 },
  { y: 0, x: 2 },
  { x: 3, y: 0 },
  { a: 0, b: 0, c: 0, x: 4 },
  { x: 5, a: 0, b: 0, c: 0, d: 0, e: 0, f: 0, g: 0, h: 0, i: 0 },
];
let s = 0;
for (let r = 0; r < 3; r++) {
  for (let i = 0; i < shapes.length; i++) s = s * 3 + getX(shapes[i]);
  for (let i = shapes.length - 1; i >= 0; i--) s = s - getX(shapes[i]);
}
print(s);
for (let i = 0; i < shapes.length; i++) setX(shapes[i], i * 10);
for (let i = 0; i < shapes.length; i++) setX(shapes[i], getX(shapes[i]) + 1);
let t = 0;
for (let i = 0; i < shapes.length; i++) t = t * 100 + shapes[i].x;
print(t, shapes[1].y, shapes[3].c);
// alternating two shapes at one site in a loop
const p = { x: 7, z: 1 };
const q = { z: 2, x: 8 };
let alt = 0;
for (let i = 0; i < 1000; i++) alt += getX(i % 2 === 0 ? p : q);
print(alt);
// a site that sees an object before and after it gains a property (the shape changes under it)
const grow = { x: 1 };
let g = 0;
for (let i = 0; i < 4; i++) {
  g = g * 10 + getX(grow);
  setX(grow, grow.x + 1);
  if (i === 1) grow.extra = 0;
}
print(g, grow.x, grow.extra);
// `length` and `push` at sites that see arrays and plain objects
function len(o) { return o.length; }
const things = [[1, 2, 3], { length: 10 }, [], { length: -1, push: 5 }, [4]];
let l = 0;
for (let i = 0; i < things.length; i++) l = l * 100 + len(things[i]) + 1;
print(l, things[3].push, things[0].push === things[2].push);
// a missing property at a site that has cached a hit
const missing = [{ x: 1 }, { y: 2 }, { x: 3 }];
let m = 0;
for (let i = 0; i < missing.length; i++) m = m * 10 + (getX(missing[i]) === undefined ? 9 : getX(missing[i]));
print(m);
