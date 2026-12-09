// Micro benchmarks of fields declared numbers (docs/language.md, "Typed fields"): a method that
// reads six fields of `this` and computes with them (`energy`), and one that writes three of them
// (`move`), on (b) a class whose fields are `f64`, (c) the same fields in a class and the class
// that extends it, (d) the same fields declared `number` (hints). Then `new` of a 3-vector whose
// constructor stores its three arguments (`new_`, each made and one field read): (b) a class whose
// fields are `f64` with initialisers of 0, made without the constructor's call (`NewStruct`); (b')
// the same class through a binding the compiler cannot prove it by (`new` as written: the
// constructor called, its fields defined at once, `InitFields`); (d) the same fields declared
// `number`. (The rows (a), struct classes, went with them: docs/language.md, "Struct classes
// (removed)".)
// Not one of bench/run.ts's programs (it prints a table of its own): `tsun-dev run
// bench/micro/fields.ts` (the `dere` build compiles the methods; `TSUN_DERE=0` interprets them).
//
// Each case is a function of its own (its call sites see one class) run `ROUNDS` times; a row is
// the best round, in nanoseconds per call of the method (per `new`), the loop around it included.

type f64 = number;

const now_ = typeof now === "function" ? now : () => performance.now();
const print_ = typeof print === "function" ? print : console.log;
const ROUNDS = 7;
const N = 2000000;

class FBody {
  x: f64 = 0; y: f64 = 0; z: f64 = 0; vx: f64 = 0.5; vy: f64 = 0.25; vz: f64 = 0.125;
  constructor(k: number) { this.x = k; this.y = k + 1; this.z = k + 2; }
  energy(): f64 { return 0.5 * (this.vx * this.vx + this.vy * this.vy + this.vz * this.vz) + this.x * this.y - this.z; }
  move(dt: f64): void { this.x += this.vx * dt; this.y += this.vy * dt; this.z += this.vz * dt; }
}

class Place {
  x: f64 = 0; y: f64 = 0; z: f64 = 0;
  constructor(k: number) { this.x = k; this.y = k + 1; this.z = k + 2; }
}
class DBody extends Place {
  vx: f64 = 0.5; vy: f64 = 0.25; vz: f64 = 0.125;
  energy(): f64 { return 0.5 * (this.vx * this.vx + this.vy * this.vy + this.vz * this.vz) + this.x * this.y - this.z; }
  move(dt: f64): void { this.x += this.vx * dt; this.y += this.vy * dt; this.z += this.vz * dt; }
}

class HBody {
  x: number = 0; y: number = 0; z: number = 0; vx: number = 0.5; vy: number = 0.25; vz: number = 0.125;
  constructor(k: number) { this.x = k; this.y = k + 1; this.z = k + 2; }
  energy(): number { return 0.5 * (this.vx * this.vx + this.vy * this.vy + this.vz * this.vz) + this.x * this.y - this.z; }
  move(dt: number): void { this.x += this.vx * dt; this.y += this.vy * dt; this.z += this.vz * dt; }
}

class FVec {
  x: f64 = 0; y: f64 = 0; z: f64 = 0;
  constructor(x: f64, y: f64, z: f64) { this.x = x; this.y = y; this.z = z; }
}
// The same class, under a name no declaration binds to it: its `new` is the call as written.
const FVecAs: typeof FVec = [FVec][0];

class HVec {
  x: number = 0; y: number = 0; z: number = 0;
  constructor(x: number, y: number, z: number) { this.x = x; this.y = y; this.z = z; }
}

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

function energyF(o: FBody, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += o.energy(); return s; }
function energyD(o: DBody, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += o.energy(); return s; }
function energyH(o: HBody, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += o.energy(); return s; }
function moveF(o: FBody, n: number): number { for (let i = 0; i < n; i++) o.move(0.001); return o.x; }
function moveD(o: DBody, n: number): number { for (let i = 0; i < n; i++) o.move(0.001); return o.x; }
function moveH(o: HBody, n: number): number { for (let i = 0; i < n; i++) o.move(0.001); return o.x; }

function newF(_: any, n: number): number { let s: f64 = 0; for (let i = 0; i < n; i++) { const v = new FVec(i, 1, 2); s += v.x; } return s; }
function newFAs(_: any, n: number): number { let s: f64 = 0; for (let i = 0; i < n; i++) { const v: FVec = new FVecAs(i, 1, 2); s += v.x; } return s; }
function newH(_: any, n: number): number { let s: f64 = 0; for (let i = 0; i < n; i++) { const v = new HVec(i, 1, 2); s += v.x; } return s; }

const rows: [string, (o: any, n: number) => number, any][] = [
  ["energy (b) f64 fields", energyF, new FBody(1)],
  ["energy (c) f64, derived", energyD, new DBody(1)],
  ["energy (d) number hints", energyH, new HBody(1)],
  ["move (b) f64 fields", moveF, new FBody(1)],
  ["move (c) f64, derived", moveD, new DBody(1)],
  ["move (d) number hints", moveH, new HBody(1)],
  ["new (b) f64 fields", newF, null],
  ["new (b') f64, as written", newFAs, null],
  ["new (d) number hints", newH, null],
];
for (const [name, f, o] of rows) {
  const [ns, sum] = best(f, o, N);
  print_(`${name.padEnd(26)} ${ns.toFixed(2).padStart(7)} ns   (${Math.round(sum)})`);
}
