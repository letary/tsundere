// @engine: a typed parameter of a function called as a value is a gate at its entry (docs/language.md, "Functions called as values"): a value that is no number is converted there, earlier than the text converts it
// What a typed parameter of a method, an arrow or a nested function does with what TypeScript
// would refuse (the accepted deviation): `+x` / `x | 0` at the entry. A string is a number from
// then on ("5" + 1 is 6, not "51"), an object's `valueOf` runs once at the entry (not where the
// text uses the value), `undefined` is NaN (0 for an i32), an i32 given 1.5 holds 1. The untyped
// text (node) prints, line by line: "51"; "x 2" (the same: the string was a number's text);
// "a, valueOf, b, valueOf"; "undefined undefined"; "1.5 -2.7 4294967301".

class C {
  plus1(v: f64): f64 {
    return v + 1
  }
  label(v: f64): string {
    return "x " + v
  }
  twice(v: f64, log: string[]): f64 {
    log.push("a")
    const r = v * 1
    log.push("b")
    return r + v
  }
  echo(v: f64): string {
    return String(v)
  }
  idx(i: i32): number {
    return i
  }
}

const c = new C()
print(c.plus1("5" as any))
print(c.label("2" as any))
const log: string[] = []
c.twice({ valueOf: () => (log.push("valueOf"), 3) } as any, log)
print(log.join(", "))
print(c.echo(undefined as any), c.idx(undefined as any))
print(c.idx(1.5 as any), c.idx(-2.7 as any), c.idx(4294967301 as any))
