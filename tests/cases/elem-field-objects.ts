// @jit: sumOf, firstOf
// An element's field read in one instruction (`GetElemFN`) off an array of an interface type
// (`Pt[]`: its elements predicted, docs/language.md), filled every way a program fills one: an
// array literal and `push` of literals (made in the type's layout), `map` and spread (ordinary
// objects), `JSON.parse` (objects whose properties are in the overflow array), a class instance
// with the same names, objects with more properties or another order. A site that meets
// ordinary objects with a number in the property turns into the read of a `number` property in
// place (`interp/fields.rs`, `prove_elem`) and hits from then on; each phase gives the untyped
// text's result, interpreted and compiled.
type f64 = number;

interface Pt {
  x: f64;
  y: f64;
}
class Cls {
  x: f64 = 0;
  y: f64 = 0;
  constructor(x: f64, y: f64) {
    this.x = x;
    this.y = y;
  }
}
function sumOf(a: Pt[]): f64 {
  let s: f64 = 0;
  for (let i = 0; i < a.length; i++) s += a[i].x * 2 + a[i].y;
  return s;
}
function firstOf(a: Pt[]): f64 {
  let s: f64 = 0;
  s += a[0].x - a[1].y;
  return s;
}
const phase = (name: string, a: Pt[]): void => {
  let s = 0;
  for (let k = 0; k < 300; k++) s += sumOf(a) + firstOf(a);
  print(name, s, sumOf(a), firstOf(a));
};

const literal: Pt[] = [
  { x: 1, y: 2 },
  { x: 3, y: 4 },
  { x: 5, y: 6 },
];
phase("literal", literal);
const pushed: Pt[] = [];
for (let i = 0; i < 20; i++) pushed.push({ x: i, y: i * 0.5 });
phase("pushed", pushed);
const mapped: Pt[] = pushed.map((p) => ({ x: p.y, y: p.x }));
phase("mapped", mapped);
const spread: Pt[] = pushed.map((p) => ({ ...p }));
phase("spread", spread);
const parsed: Pt[] = JSON.parse(JSON.stringify(pushed));
phase("parsed", parsed);
const bigger: Pt[] = JSON.parse('[{"a":1,"b":2,"c":3,"d":4,"e":5,"f":6,"g":7,"h":8,"y":9,"x":10},{"y":1,"x":2}]');
phase("parsed, more keys", bigger);
phase("instances", [new Cls(1, 2), new Cls(3, 4)]);
const mixed: Pt[] = [literal[0], mapped[1], parsed[2], new Cls(7, 8), { y: 9, x: 10 }, { x: 11, y: 12, z: 13 } as Pt];
phase("mixed", mixed);
const odd: Pt[] = [{ x: "4", y: 1 } as unknown as Pt, { x: 2, y: null } as unknown as Pt, { y: 3 } as Pt];
print("not numbers", sumOf(odd) * 1, firstOf(odd) * 1);
phase("literal again", literal);
phase("parsed again", parsed);
