// @jit: makeA, makeB
// What keeps an ordinary class's `new` the constructor's call: a constructor that does anything
// but store its parameters (a call, a side effect, a test of something else, `this` handed out,
// `new.target` read, a parameter given a default), an initialiser that is no constant, a private
// member, a class that extends another; and, at run time, what the layout the direct `new` writes
// by (`Proto::inst_whole`) no longer holds for: a setter or a getter put up the prototype chain
// under a name the constructor assigns (on the class's prototype, on `Object.prototype`, a
// prototype set under the class's), which the constructor's assignment calls. A class extended
// after the fact, a base class given another prototype, a class's `prototype` replaced (a
// TypeError: it is read-only) change nothing. Compiled code that made instances directly finds the
// setter too. Each result is JS's.
const log: string[] = []

class A {
  x: f64 = 0
  declare tag: string
  constructor(x: number, tag: string) {
    this.x = x
    this.tag = tag
  }
}

function makeA(i: f64): A { return new A(i, "a") }
function sumA(n: i32): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) s = s + makeA(f64(i)).x
  return s
}

const keys = (o: object) => Object.keys(o).join(",")
print(sumA(40), keys(makeA(1)), makeA(2).tag)
// A setter of `tag` on the class's prototype: the constructor's assignment calls it, from compiled
// code too, and `tag` is no own property.
Object.defineProperty(A.prototype, "tag", {
  set(v: string) { log.push("set " + v) },
  get() { return "got" },
  configurable: true,
})
const a1 = makeA(3)
print(sumA(5), keys(a1), a1.tag, Object.getOwnPropertyNames(a1).join(","), log.length, log[0])
// Gone again: an own property once more.
delete (A.prototype as any).tag
print(keys(makeA(4)), makeA(5).tag, sumA(3))
// On `Object.prototype`, then on a prototype set under the class's.
log.length = 0
Object.defineProperty(Object.prototype, "tag", { set(v: string) { log.push("obj " + v) }, configurable: true })
print(keys(makeA(6)), log.join(","))
delete (Object.prototype as any).tag
log.length = 0
const mid = Object.create(Object.prototype, { tag: { set(v: string) { log.push("mid " + v) }, configurable: true } })
Object.setPrototypeOf(A.prototype, mid)
print(keys(makeA(7)), log.join(","), makeA(8) instanceof A)
Object.setPrototypeOf(A.prototype, Object.prototype)
print(keys(makeA(9)), sumA(4))

// A class extended after the fact, a base class given another prototype: `new A` is as it was.
class Sub extends A {
  extra = 1
}
const sub = new Sub(1, "s")
print(keys(sub), keys(makeA(10)))
class Other {
  o = 1
}
Object.setPrototypeOf(A, Other)
print(keys(makeA(11)), keys(new A(12, "t")), makeA(13).x)
try {
  ;(A as any).prototype = {}
} catch (e) {
  print((e as Error).name)
}
print(keys(makeA(14)), Object.getPrototypeOf(makeA(15)) === A.prototype)

// Constructors that do more than their stores: each one's effects, in order.
class Calls {
  x: f64 = 0
  constructor(x: number) {
    log.push("calls")
    this.x = x
  }
}
const seen: object[] = []
class Escapes {
  x: f64 = 0
  constructor(x: number) {
    this.x = x
    seen.push(this)
  }
}
class Tests {
  x: f64 = 0
  y: f64 = 0
  constructor(x: number, y: number) {
    this.x = x
    if (x > 1) this.y = y
  }
}
class Target {
  x: f64 = 0
  declare kind: string
  constructor(x: number) {
    this.x = x
    this.kind = new.target === Target ? "own" : "sub"
  }
}
class Defaults {
  x: f64 = 0
  constructor(x: number = 5) {
    this.x = x
  }
}
class NotConstant {
  x: f64 = Math.PI
  list: number[] = []
  constructor(x: number) {
    this.x = x
  }
}
class Private {
  x: f64 = 0
  #p = 1
  constructor(x: number) {
    this.x = x
  }
  p() { return this.#p }
}
class Base {
  x: f64 = 0
  constructor(x: number) {
    this.x = x
  }
}
class Derived extends Base {
  y: f64 = 2
  constructor(x: number) {
    super(x)
  }
}
log.length = 0
const made = [new Calls(1), new Escapes(2), new Tests(1, 2), new Tests(3, 4), new Target(1), new Defaults(), new NotConstant(2), new Private(3), new Derived(4)]
print(log.join(","), seen.length, seen[0] === made[1])
for (const m of made) print(keys(m), JSON.stringify(m))
print((new Target(2) as any).kind, (Reflect.construct(Target, [3], Derived) as any).kind, (made[7] as Private).p())

// A typed field given what is no number, in compiled code: the constructor runs, as the generic
// `new` runs it (what the field holds then is the engine's: docs/language.md, "Typed fields";
// here only compared).
class B {
  x: f64 = 0
  y: i32 = 0
  constructor(x: number, y: number) {
    this.x = x
    this.y = y
  }
}
function makeB(x: any, y: any): B { return new B(x, y) }
for (let i = 0; i < 30; i++) makeB(i, i)
const o1: string[] = []
const o2: string[] = []
const val = (log: string[], name: string, r: number) => ({ valueOf() { log.push(name); return r } })
const b1 = makeB(val(o1, "x", 1.5), val(o1, "y", 2.5))
const b2 = Reflect.construct(B, [val(o2, "x", 1.5), val(o2, "y", 2.5)]) as B
const c1 = makeB("2", "3.9")
const c2 = Reflect.construct(B, ["2", "3.9"]) as B
print(o1.join(",") === o2.join(","), String(b1.x) === String(b2.x), String(b1.y) === String(b2.y), keys(b1), keys(c1), String(c1.y) === String(c2.y))
