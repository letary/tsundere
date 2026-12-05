// @engine: a constructor's typed parameter is a gate at its entry, as a method's (docs/language.md, "Functions called as values"): a value that is no number is converted there, earlier than the text converts it
// What the gates do with what TypeScript would refuse. The untyped text (node) prints, line by
// line: {"x":"3","y":4,"n":1.9}; "3" + 1 is "31"; valueOf runs where the body uses the value,
// after the field initialisers; 2.5; the branch of a truthy 0.5; undefined fields; the class error.
class V implements Struct {
  x: f64
  y: f64
  n: i32
  constructor(x: f64, y: f64, n: i32) { this.x = x; this.y = y; this.n = n }
}
// a string is a number from the entry on, an i32 given 1.9 holds 1
print(JSON.stringify(new V("3" as any, 4, 1.9 as any)))
class S {
  s: unknown
  constructor(a: f64) { this.s = a + 1 }
}
print(new S("3" as any).s)
// the gate runs before the field initialisers, once
const log: string[] = []
class O {
  f = log.push("field")
  constructor(x: f64) { log.push("body " + x + " " + x) }
}
new O({ valueOf() { log.push("valueOf"); return 7 } } as any)
print(log.join(", "))
// `new` of a struct class made without its call (`NewStruct`) converts as the constructor does:
// an i32 parameter stored into an f64 field holds 2
class W implements Struct {
  a: f64
  constructor(n: i32) { this.a = n }
}
print(new W(2.5 as any).a)
// a test of an i32 parameter sees the converted value
class T implements Struct {
  v: f64
  constructor(on: i32) {
    if (on) this.v = 1
    else this.v = 2
  }
}
print(new T(0.5 as any).v)
// missing arguments are NaN / 0
const m = new V(...([] as unknown as [f64, f64, i32]))
print(m.x, m.y, m.n)
// a call without `new` throws the class's error before any gate runs
try {
  ;(V as any)({ valueOf() { throw new Error("gate ran") } })
} catch (e) {
  print((e as Error).message)
}
// a nested `new` in a gate's valueOf leaves the outer constructor its own new target
class NT {
  t: boolean
  constructor(x: f64) { this.t = new.target === NT }
}
print(new NT({ valueOf() { new NT(1); return 1 } } as any).t)
