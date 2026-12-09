// @jit: total, step, energy, rename
// Declared fields read and written in compiled code (crates/jit/src/plan/fields.rs: such accesses
// of one value are a field group, one proof for all of them; compiled code leaves where it
// fails, and the interpreter's handler reads or writes as written). Loops over receivers that are
// not always what the declaration says: subclasses whose base fields are where the base has them,
// a subclass whose layout leaves a field out (an accessor of its prototype), a plain object, an
// instance that left its layout halfway, null in the middle. Each result is the untyped text's.
type f64 = number;

class Vec3 {
  x: f64 = 0;
  y: f64 = 0;
  z: f64 = 0;
  constructor(x: number, y: number, z: number) {
    this.x = x;
    this.y = y;
    this.z = z;
  }
}
class Node3 {
  pos: Vec3;
  name: string;
  mass: number = 1;
  parent: Node3 | null = null;
  constructor(name: string, k: number) {
    this.name = name;
    this.pos = new Vec3(k, k + 1, k + 2);
  }
  energy(): number {
    return this.mass * (this.pos.x + this.pos.y + this.pos.z);
  }
}
class Model extends Node3 {
  mesh = "m";
}
class Light extends Node3 {
  power: number = 3;
}
class Camera extends Node3 {
  fov: number = 60;
  zoom: number = 1;
}
class Odd extends Node3 {
  get mass(): number {
    return 100;
  }
  set mass(v: number) {}
}

function total(xs: Node3[]): string {
  let s = 0;
  let names = "";
  for (let i = 0; i < xs.length; i++) {
    const n = xs[i];
    s += n.mass * n.pos.x;
    names += n.name;
  }
  return s + " " + names.length;
}
function step(n: Node3, dt: number): number {
  n.mass = n.mass + dt;
  n.name = n.name.length > 40 ? "reset" : n.name + "+";
  return n.mass;
}
function energy(xs: Node3[]): number {
  let e = 0;
  for (const x of xs) e += x.energy();
  return e;
}
function rename(n: Node3, s: string): string {
  n.name = s;
  n.parent = n;
  return n.name + (n.parent === n);
}

function safely(f: () => unknown): string {
  try {
    return String(f());
  } catch (e) {
    return (e as Error).constructor.name + ": " + (e as Error).message;
  }
}

const same: Node3[] = [];
for (let i = 0; i < 50; i++) same.push(new Node3("n" + i, i));
const mixed: Node3[] = [];
for (let i = 0; i < 60; i++) {
  const k = i % 3;
  mixed.push(k === 0 ? new Model("m", i) : k === 1 ? new Light("l", i) : new Camera("c", i));
}
for (let r = 0; r < 3; r++) {
  print("same", total(same), energy(same));
  print("mixed", total(mixed), energy(mixed));
}

const odd: Node3[] = [...same.slice(0, 5), new Odd("odd", 7), ...same.slice(5, 10)];
print("odd", total(odd), energy(odd));

const plain = [same[0], { mass: "2", pos: { x: 3 }, name: "pl", energy: () => 0.5 } as unknown as Node3, same[1]];
for (let r = 0; r < 3; r++) print("plain", total(plain), energy(plain));

const left = same.slice(0, 6).map((n) => new Node3(n.name, 3));
(left[3] as any).extra = true;
delete (left[4] as any).mass;
Object.defineProperty(left[5], "name", { get: () => "got" });
for (let r = 0; r < 3; r++) print("left", total(left), energy(left));

print("null", safely(() => total([same[0], null as unknown as Node3, same[1]])));
print("undefined", safely(() => step(undefined as unknown as Node3, 1)));

let st = "";
for (let i = 0; i < 300; i++) {
  const n = i % 50 === 49 ? (({ mass: 1, name: "x" }) as unknown as Node3) : mixed[i % 60];
  st = String(step(n, 0.5));
}
print("step", st, mixed[0].name.length, mixed[1].mass);

const frozen = Object.freeze(new Model("fz", 1));
for (let i = 0; i < 4; i++) {
  print("rename", rename(mixed[i], "r" + i), safely(() => rename(frozen, "no")));
}
print("frozen", frozen.name, frozen.parent);
const prim = Object.create(Node3.prototype);
print("bare", safely(() => rename(prim, "p")), prim.name);
