// @jit: churn, chain, literals, cells, local
// An object of a typed layout whose fields are all numbers holds nothing to release, so freeing it
// is giving its cell back (docs/values.md, "Reference counting"), in compiled code inline. Made
// and dropped in loops: instances of a class, of a class that extends one, of a class made anew
// by each call (a prototype of its own, which its instances hold), literals of a declared type;
// beside what is freed as before: a layout with a field of any kind, an instance that took a
// private name or a `WeakMap`'s entry (keys past the layout's fields), one that left its layout,
// a frozen one. The stats executors check that every count comes back.
class Vec3 {
  x: f64 = 0
  y: f64 = 0
  z: f64 = 0
  constructor(x: number, y: number, z: number) {
    this.x = x
    this.y = y
    this.z = z
  }
  add(o: Vec3): Vec3 {
    return new Vec3(this.x + o.x, this.y + o.y, this.z + o.z)
  }
  scale(k: f64): Vec3 {
    return new Vec3(this.x * k, this.y * k, this.z * k)
  }
}

class Cell {
  n: i32 = 0
  w: f64 = 1
  constructor(n: number) {
    this.n = n
  }
}
class Cell3 extends Cell {
  d: f64 = 0.5
}

class Named {
  x: f64 = 0
  tag: string
  constructor(tag: string) {
    this.tag = tag
  }
}

class Secret {
  x: f64 = 0
  #k = 2
  constructor(x: number) {
    this.x = x
  }
  k(): number {
    return this.#k * this.x
  }
}

type P2 = { x: f64; y: f64 }

function churn(n: i32): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) {
    const v: Vec3 = new Vec3(i, 1, 2)
    s += v.x + v.z
  }
  return s
}

function chain(w: Vec3, n: i32): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) {
    const v: Vec3 = w.scale(0.5).add(w)
    s += v.x + v.y
  }
  return s
}

function literals(n: i32): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) {
    const p: P2 = { x: i, y: 2 }
    s += p.x * p.y
  }
  return s
}

function cells(n: i32): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) {
    const c: Cell = new Cell(i)
    const d: Cell3 = new Cell3(i + 1)
    s += c.n * c.w + d.n * d.d
  }
  return s
}

// A class of its own each call: its instances count its prototype, the last one's going.
function local(n: i32): f64 {
  class Tmp {
    a: f64 = 1.5
    b: i32 = 2
  }
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) {
    const t: Tmp = new Tmp()
    s += t.a * t.b + i
  }
  return s
}

function named(n: number): string {
  let last = ""
  for (let i = 0; i < n; i++) {
    const o = new Named("t" + i)
    last = o.tag + o.x
  }
  return last
}

function secrets(n: number): number {
  let s = 0
  for (let i = 0; i < n; i++) s += new Secret(i).k()
  return s
}

// Some kept, the rest dropped: a kept one's cell is not given back.
function held(n: number): number {
  const kept: Vec3[] = []
  for (let i = 0; i < n; i++) {
    const v = new Vec3(i, -i, 1)
    if (i % 7 === 0) kept.push(v)
  }
  let s = 0
  for (const v of kept) s += v.x + v.y + v.z
  return s
}

// A WeakMap's entry is a key of the instance past its layout's fields: the instance frees what
// the entry holds.
function weakKeys(n: number): string {
  const m = new WeakMap<Vec3, { i: number }>()
  const kept: Vec3[] = []
  for (let i = 0; i < n; i++) {
    const v = new Vec3(i, 0, 0)
    m.set(v, { i })
    if (i % 3 === 0) kept.push(v)
  }
  let s = 0
  for (const v of kept) s += m.get(v)!.i
  return kept.length + ":" + s
}

// Left its layout (a property added), or closed: an ordinary object from then on.
function left(n: number): number {
  let s = 0
  for (let i = 0; i < n; i++) {
    const v = new Vec3(i, 1, 1)
    if (i % 2 === 1) (v as any).extra = { i }
    if (i % 5 === 0) Object.freeze(v)
    s += v.x + ((v as any).extra ? (v as any).extra.i : 0)
  }
  return s
}

const w = new Vec3(1, 2, 3)
for (let round = 0; round < 3; round++) {
  print(churn(1000), chain(w, 500), literals(300), cells(200), local(100))
}
print(named(100), secrets(100), held(100), weakKeys(30), left(40))
const kept = new Vec3(4, 5, 6)
print(kept.add(kept.scale(2)).x, JSON.stringify(kept))
