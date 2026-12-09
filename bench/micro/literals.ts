// Micro benchmarks of object literals made in typed layouts (docs/objects.md, "Literal layouts";
// docs/language.md, "Typed fields"): a function that reads six properties of an object it is
// given by its declared type and computes with them (`energy`), and one that writes three of them
// (`move`), on (a) a literal of a type whose properties are `f64`, (b) an instance of an ordinary
// class whose fields are `f64` (bench/micro/fields.ts's (b)), (c) a literal of a type whose
// properties are `number` (hints), (d) an ordinary literal (made where nothing declares its type)
// given to the same function as (a): every typed read misses its guard. And the making of one:
// (e) a typed literal, (f) the same literal of `number` hints, (g) `new` of the class.
// Not one of bench/run.ts's programs (it prints a table of its own): `tsun-dev run
// bench/micro/literals.ts` (the `dere` build compiles the functions; `TSUN_DERE=0` interprets them).
//
// Each case is a function of its own (its call sites see one shape) run `ROUNDS` times; a row is
// the best round, in nanoseconds per call of the function, the loop around it included.

type f64 = number;

const now_ = typeof now === "function" ? now : () => performance.now();
const print_ = typeof print === "function" ? print : console.log;
const ROUNDS = 7;
const N = 2000000;

type TBody = { x: f64; y: f64; z: f64; vx: f64; vy: f64; vz: f64 };
type HBody = { x: number; y: number; z: number; vx: number; vy: number; vz: number };

class FBody {
  x: f64 = 0; y: f64 = 0; z: f64 = 0; vx: f64 = 0.5; vy: f64 = 0.25; vz: f64 = 0.125;
  constructor(k: number) { this.x = k; this.y = k + 1; this.z = k + 2; }
}

function typedBody(k: number): TBody { return { x: k, y: k + 1, z: k + 2, vx: 0.5, vy: 0.25, vz: 0.125 }; }
function hintedBody(k: number): HBody { return { x: k, y: k + 1, z: k + 2, vx: 0.5, vy: 0.25, vz: 0.125 }; }
function plainBody(k: number) { return { x: k, y: k + 1, z: k + 2, vx: 0.5, vy: 0.25, vz: 0.125 }; }

function energyT(o: TBody): f64 { return 0.5 * (o.vx * o.vx + o.vy * o.vy + o.vz * o.vz) + o.x * o.y - o.z; }
function energyF(o: FBody): f64 { return 0.5 * (o.vx * o.vx + o.vy * o.vy + o.vz * o.vz) + o.x * o.y - o.z; }
function energyH(o: HBody): number { return 0.5 * (o.vx * o.vx + o.vy * o.vy + o.vz * o.vz) + o.x * o.y - o.z; }
function energyP(o: TBody): f64 { return 0.5 * (o.vx * o.vx + o.vy * o.vy + o.vz * o.vz) + o.x * o.y - o.z; }
function moveT(o: TBody, dt: f64): void { o.x += o.vx * dt; o.y += o.vy * dt; o.z += o.vz * dt; }
function moveF(o: FBody, dt: f64): void { o.x += o.vx * dt; o.y += o.vy * dt; o.z += o.vz * dt; }
function moveH(o: HBody, dt: number): void { o.x += o.vx * dt; o.y += o.vy * dt; o.z += o.vz * dt; }
function moveP(o: TBody, dt: f64): void { o.x += o.vx * dt; o.y += o.vy * dt; o.z += o.vz * dt; }

function best(f: (o: any, n: number) => number, o: any, n: number): [number, number] {
  let t = Infinity;
  let sum = 0;
  for (let r = 0; r < ROUNDS; r++) {
    const t0 = now_();
    sum += f(o, n);
    t = Math.min(t, now_() - t0);
  }
  return [(t * 1e6) / n, sum];
}

function energyA(o: TBody, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += energyT(o); return s; }
function energyB(o: FBody, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += energyF(o); return s; }
function energyC(o: HBody, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += energyH(o); return s; }
function energyD(o: TBody, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += energyP(o); return s; }
function moveA(o: TBody, n: number): number { for (let i = 0; i < n; i++) moveT(o, 0.001); return o.x; }
function moveB(o: FBody, n: number): number { for (let i = 0; i < n; i++) moveF(o, 0.001); return o.x; }
function moveC(o: HBody, n: number): number { for (let i = 0; i < n; i++) moveH(o, 0.001); return o.x; }
function moveD(o: TBody, n: number): number { for (let i = 0; i < n; i++) moveP(o, 0.001); return o.x; }
function makeE(_: unknown, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += typedBody(i).z; return s; }
function makeF(_: unknown, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += hintedBody(i).z; return s; }
function makeG(_: unknown, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += new FBody(i).z; return s; }

const rows: [string, (o: any, n: number) => number, any][] = [
  ["energy (a) typed literal", energyA, typedBody(1)],
  ["energy (b) class, f64", energyB, new FBody(1)],
  ["energy (c) literal, number", energyC, hintedBody(1)],
  ["energy (d) plain as typed", energyD, plainBody(1)],
  ["move (a) typed literal", moveA, typedBody(1)],
  ["move (b) class, f64", moveB, new FBody(1)],
  ["move (c) literal, number", moveC, hintedBody(1)],
  ["move (d) plain as typed", moveD, plainBody(1)],
  ["make (e) typed literal", makeE, null],
  ["make (f) literal, number", makeF, null],
  ["make (g) new of the class", makeG, null],
];
for (const [name, f, o] of rows) {
  const [ns, sum] = best(f, o, N);
  print_(`${name.padEnd(28)} ${ns.toFixed(2).padStart(7)} ns   (${Math.round(sum)})`);
}
