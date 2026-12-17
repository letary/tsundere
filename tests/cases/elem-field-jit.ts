// @jit: sum, pair, pinch, spread
// Elements' number fields read in loops (`GetElemFN`, `GetElemFNI`), compiled: the array, the
// index and the element's shape tested inline, the slot read at once. The loops then meet what
// the declaration does not promise, phase after phase: a subclass, objects of other shapes, a
// getter, a hole, null, a proxy, a typed array; compiled code leaves where its test fails, is
// compiled again with the slow path in it, and every phase gives the untyped text's result.
// `spread` reads fields declared `number` (a hint: no layout to prove, the value tested).
type f64 = number;
type i32 = number;

class P {
  x: f64 = 0;
  y: f64 = 0;
  n: i32 = 0;
  constructor(x: f64, y: f64, n: i32) {
    this.x = x;
    this.y = y;
    this.n = n;
  }
}
class Q extends P {
  z: f64 = 1;
}

function sum(a: P[]): f64 {
  let s: f64 = 0;
  for (let i = 0; i < a.length; i++) s += a[i].x * a[i].y + a[i].n;
  return s;
}
function pair(a: P[]): f64 {
  let s: f64 = 0;
  for (let i = 0; i < a.length; i++) {
    for (let j = 0; j < a.length; j++) s += a[i].x - a[j].y;
  }
  return s;
}
function pinch(f: P[]): f64 {
  if (f.length === 2) {
    const dx = f[0].x - f[1].x,
      dy = f[0].y - f[1].y;
    return Math.sqrt(dx * dx + dy * dy) + f[1].n;
  }
  return -1;
}
class Finger {
  id: number;
  x: number;
  y: number;
  constructor(id: number, x: number, y: number) {
    this.id = id;
    this.x = x;
    this.y = y;
  }
}
function spread(f: Finger[]): f64 {
  let s: f64 = 0;
  for (let k = 0; k < 10; k++) {
    if (f.length === 2) {
      const dx = f[0].x - f[1].x,
        dy = f[0].y - f[1].y;
      s += Math.sqrt(dx * dx + dy * dy) * 0.001;
    }
  }
  return s;
}
const guarded = (f: () => number): string => {
  try {
    return String(f());
  } catch (e) {
    return (e as Error).message;
  }
};
const run = (name: string, a: P[], times: number): void => {
  let s = 0,
    p = 0,
    q = 0;
  for (let k = 0; k < times; k++) {
    s += sum(a);
    p += pair(a);
    q += pinch(a.slice(0, 2));
  }
  print(name, s, p, q);
};

const ps: P[] = [];
for (let i = 0; i < 20; i++) ps.push(new P(i * 0.5, 20 - i, i));
run("instances", ps, 200);
const mixed = ps.slice();
mixed[3] = new Q(1, 2, 3);
mixed[0] = new Q(-1, -2, -3);
run("subclass", mixed, 100);
const any = (x: unknown): P[] => x as P[];
const shapes = any(ps.map((p, i) => (i % 3 === 0 ? { n: p.n, y: p.y, x: p.x } : i % 3 === 1 ? { x: p.x, y: p.y, n: p.n, w: 0 } : p)));
run("other shapes", shapes, 100);
const log: string[] = [];
const withGetter = any(ps.slice());
withGetter[1] = any([{ get x() { log.push("x"); return 7; }, y: 1, n: 0 }])[0];
run("getter", withGetter, 20);
print("getter calls", log.length);
const proxied = any(new Proxy(ps.slice(0, 4), {}));
run("proxy array", proxied, 20);
const proxyElem = any(ps.slice(0, 4));
proxyElem[0] = new Proxy(ps[0], {});
run("proxy element", proxyElem, 20);
print("typed array", sum(any(new Float64Array(4))), pair(any(new Float64Array(2))), pinch(any(new Float64Array(2))));
const holey = any([new P(1, 2, 3), , new P(4, 5, 6)]);
print("hole", guarded(() => sum(holey)), guarded(() => pinch(holey.slice(1))));
print("null", guarded(() => sum(any([ps[0], null]))), guarded(() => pinch(any([undefined, ps[1]]))));
const deleted = new P(9, 9, 9);
delete (deleted as any).y;
print("deleted", sum([ps[0], deleted]), pinch([ps[0], deleted]));
run("instances again", ps, 200);
const fingers = [new Finger(1, 200, 300), new Finger(2, 400, 300)];
let spreads = 0;
for (let k = 0; k < 2000; k++) {
  fingers[0].x = 200 - (k % 120) * 0.5;
  fingers[1].x = 400 + (k % 120) * 0.5;
  spreads += spread(fingers);
}
print("fingers", spreads);
fingers[1].y = "300" as unknown as number;
print("a string", spread(fingers));
fingers[1] = { id: 3, y: 1, x: 2 } as Finger;
print("a literal", spread(fingers), guarded(() => spread([fingers[0], undefined as unknown as Finger])));
const finger = new Finger(4, 5, 6);
for (let k = 0; k < 500; k++) spreads += spread([finger, fingers[0]]);
print("fingers again", spreads);
