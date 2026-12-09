// Micro benchmarks of fields declared numbers (docs/language.md, "Typed fields"): a method that
// reads six fields of `this` and computes with them (`energy`), and one that writes three of them
// (`move`), on (b) a class whose fields are `f64`, (c) the same fields in a class and the class
// that extends it, (d) the same fields declared `number` (hints). Then `new` of a 3-vector whose
// constructor stores its three arguments (`new_`, each made and one field read): (b) a class whose
// fields are `f64` with initialisers of 0, made without the constructor's call (`NewStruct`); (b')
// the same class through a binding the compiler cannot prove it by (`new` as written: the
// constructor called, its fields defined at once, `InitFields`); (d) the same fields declared
// `number`. (The rows (a), struct classes, went with them: docs/language.md, "Struct classes
// (removed)".) Then declared fields of any kind read and written off predicted instances (the rows
// of `declared`, below).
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

// Declared fields of any kind (docs/language.md, "Declared fields"): a read or a write of a field
// off a receiver predicted an instance of its class is `GetFieldD` / `SetFieldD` (a field group's
// member in compiled code), where it was a property read (`GetProp`).
class PF {
  x: f64 = 1.5; y: f64 = 2.5; z: f64 = 0.25;
}
class PN {
  x: number = 1.5; y: number = 2.5; z: number = 0.25;
}
class PU {
  x: any = 1.5; y: any = 2.5; z: any = 0.25; tag: string = "u";
}
class Pos {
  x: f64 = 1; y: f64 = 2; z: f64 = 3;
}
class Rig {
  pos: Pos = new Pos(); name: string = "rig"; mass: number = 2; v: any = 3;
  update(dt: number): number { return this.mass * dt; }
}
class Ent {
  body: Rig = new Rig();
  items: Rig[] = [new Rig(), new Rig(), new Rig(), new Rig()];
  label: string = "ent";
  chain(n: number): number { let s: f64 = 0; for (let i = 0; i < n; i++) s += this.body.pos.x; return s; }
  elems(n: number): number { let s = 0; for (let i = 0; i < n; i++) s += this.items[i & 3].v; return s; }
  calls(n: number): number { let s = 0; for (let i = 0; i < n; i++) s += this.body.update(0.5); return s; }
}
function pick(a: any, b: any): any { return a; }
function sumF(p: PF, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + p.x * p.y + p.z; return s; }
function sumN(p: PN, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + p.x * p.y + p.z; return s; }
function sumU(p: PU, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + p.x * p.y + p.z; return s; }
function lone(e: Ent, n: number): number { let k = 0; for (let i = 0; i < n; i++) if (pick(e.label, e.body) === "ent") k++; return k; }

// An SDK-like function: field reads of three objects, a few operations, two method calls, a store.
class Tf { x: number = 3; y: number = 4; rot: number = 0; scale: number = 1; dirty: boolean = false; parent: Tf | null = null; }
class Cam { x: number = 1; y: number = 1; zoom: number = 2; fade: number = 0.5; name: string = "cam"; }
class Out {
  count: number = 0; last: any = 0; buf: number[] = [];
  push(a: number, b: number): void { this.last = a + b; }
  tint(c: string, a: number): number { return c.length * a; }
}
class Sprite { tf: Tf = new Tf(); color: string = "red"; alpha: number = 1; visible: boolean = true; frame: number = 2; }
function draw(s: Sprite, cam: Cam, out: Out): number {
  if (!s.visible) return 0;
  const tf = s.tf;
  if (tf.dirty) tf.dirty = false;
  const parent = tf.parent;
  const zoom = cam.zoom;
  out.push(tf.x * zoom, tf.y * zoom);
  out.count = out.count + 1;
  out.last = parent === null ? cam.name : parent;
  return out.tint(s.color, s.alpha * cam.fade) + s.frame;
}
function drawLoop(o: [Sprite, Cam, Out], n: number): number { let s = 0; for (let i = 0; i < n; i++) s += draw(o[0], o[1], o[2]); return s; }

// Three subclasses through one function, and a receiver declared but a plain object.
class NodeB { pos: Pos = new Pos(); mass: any = 2; name: string = "n"; }
class ModelB extends NodeB { mesh = "m"; }
class LightB extends NodeB { power = 3; }
class CameraB extends NodeB { fov = 60; zoom = 1; }
function weigh(xs: NodeB[], n: number): number { let s = 0; for (let i = 0; i < n; i++) { const x = xs[i % 3]; s += x.mass + x.name.length; } return s; }
function weighOne(x: NodeB): number { return x.mass + x.name.length + x.pos.x; }
function weighCalls(xs: NodeB[], n: number): number { let s = 0; for (let i = 0; i < n; i++) s += weighOne(xs[i & 3]); return s; }

const subs = [new ModelB(), new LightB(), new CameraB()];
const fakes = [new NodeB(), new NodeB(), new NodeB(), { pos: { x: 1 }, mass: 2, name: "p" } as unknown as NodeB];
const reals = [new NodeB(), new NodeB(), new NodeB(), new NodeB()];

const declared: [string, (o: any, n: number) => number, any][] = [
  ["sum, f64 fields", sumF, new PF()],
  ["sum, number fields", sumN, new PN()],
  ["sum, any fields", sumU, new PU()],
  ["lone reads as arguments", lone, new Ent()],
  ["chain this.body.pos.x", (e: Ent, n: number) => e.chain(n), new Ent()],
  ["this.items[i].v", (e: Ent, n: number) => e.elems(n), new Ent()],
  ["this.body.update(dt)", (e: Ent, n: number) => e.calls(n), new Ent()],
  ["SDK-like draw()", drawLoop, [new Sprite(), new Cam(), new Out()]],
  ["three subclasses, a loop", weigh, subs],
  ["calls, all as declared", weighCalls, reals],
  ["calls, a quarter plain", weighCalls, fakes],
];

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
const filter = typeof FILTER === "string" ? FILTER : typeof process !== "undefined" ? process.argv[2] : undefined;
for (const [name, f, o] of [...rows, ...declared]) {
  if (filter !== undefined && !name.includes(filter)) continue;
  const [ns, sum] = best(f, o, N);
  print_(`${name.padEnd(26)} ${ns.toFixed(2).padStart(7)} ns   (${Math.round(sum)})`);
}
