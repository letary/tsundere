// @jit: throwing, drain, Odd, Tagged
// Creation in compiled code (`codegen.rs`, "Allocation", `new_inline`): array literals (a dense one
// made dense at once, a template's, a long one), object literals, `new` of struct classes and of
// ordinary classes with the instance made inline and the constructor (compiled when it is called
// twice; a `NewStruct` of `V2` runs none) entered from compiled code; a constructor that throws, caught in the compiled caller
// and outside it; one that reads `new.target`; a class whose prototype is replaced (the cache no
// longer holds: the VM's `new`); allocation at the bottom of a recursion as deep as the stack
// allows; the free lists drained (every allocation the VM's) and refilled. Under the fuel modes
// every third allocation takes the VM's path; under `TSUN_GC_STRESS` the collector runs at every
// native call between them.
class V2 implements Struct {
  x: f64
  y: f64
  constructor(x: number, y: number) {
    this.x = x
    this.y = y
  }
  add(o: V2): V2 {
    return new V2(this.x + o.x, this.y + o.y)
  }
}
class Odd implements Struct {
  n: i32
  ref: f64[]
  constructor(n: number) {
    if (n < 0) throw new RangeError("negative " + n)
    this.n = n
    this.ref = [n, n + 0.5]
  }
}
class Tagged implements Struct {
  k: f64
  constructor(k: number) {
    this.k = new.target === Tagged ? k : -k
  }
}
class Plain {
  constructor(a: number, b: string) {
    this.a = a
    this.b = b
  }
}
function Old(this: any, v: number) {
  this.v = v
}

function literals(n: i32): number {
  let s = 0
  let keep: any = null
  for (let i = 0; i < n; i++) {
    const x: f64 = i
    const d: f64[] = [x, x * 2, 3, 4]
    const w: i32[] = [i, 1, 2]
    const plain = [x, "s", null, undefined, d]
    const t = [1, 2, 3]
    const o = { a: x, b: d, c: "c" }
    const big = [x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x,
      x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x]
    s += d[1] + w[0] + (plain[4] as f64[])[0] + t[2] + o.a + o.b[3] + big.length + big[61]
    if (i === n - 1) keep = [d, w, plain, t, o, big.length]
  }
  print(JSON.stringify(keep))
  return s
}

function structs(n: i32): number {
  let acc = new V2(0, 0)
  let s = 0
  for (let i = 0; i < n; i++) {
    acc = acc.add(new V2(i, 1))
    const p = new Plain(i, "p")
    const t = new Tagged(i)
    s += t.k + p.a
  }
  return acc.x + acc.y + s
}

function throwing(n: i32): string {
  let caught = 0
  let made = 0
  for (let i = -3; i < n; i++) {
    try {
      const o = new Odd(i)
      made += o.n + o.ref.length
    } catch (e) {
      caught++
    }
  }
  return caught + " " + made
}

function deep(n: i32): number {
  const v = new V2(n, n)
  const a: f64[] = [n, 1]
  return n <= 0 ? v.x + a[1] : deep(i32(n - 1)) + v.y + a[0] * 0 + 1
}

function drain(n: i32): number {
  const all: V2[] = []
  for (let i = 0; i < n; i++) all.push(new V2(i, -i))
  let s = 0
  for (let i = 0; i < n; i++) s += all[i].x + all[i].y + [all[i].x][0]
  all.length = 0
  for (let i = 0; i < n; i++) s += new V2(i, 2).y
  return s
}

print(literals(300))
print(structs(1000))
print(throwing(5))
try {
  print(new Odd(-1).n)
} catch (e) {
  print("outside:", (e as Error).message)
}
// A function constructor whose prototype changes: the instance's shape is the new one's.
const proto1 = { kind: "one" }
const proto2 = { kind: "two" }
;(Old as any).prototype = proto1
function makeOld(n: i32): string {
  let out = ""
  for (let i = 0; i < n; i++) {
    if (i === 2) (Old as any).prototype = proto2
    const o = new (Old as any)(i)
    out += o.kind + o.v + ","
  }
  return out
}
print(makeOld(4))
// Deep enough to run out of stack: the RangeError, then the same again, shallow.
try {
  print(deep(1000000))
} catch (e) {
  print((e as Error).constructor.name)
}
print(deep(50))
print(drain(20000))
