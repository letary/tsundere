// @engine: a typed field holds a number of its kind (docs/language.md, "Typed fields"): what a setter stores there is converted, where node keeps the value as it is
// A setter whose code is `this.f = v` into a typed field (interp/accessors.rs, `plain_setter`):
// a number is stored as the field's kind without the setter's frame, as its store converts it
// (an int32 as a double into an f64, a double cut by ToInt32 into an i32); anything else is
// converted in the frame, as before (a `valueOf` runs once, in order). An instance that has left
// its typed layout (a property added) stores what it is given, at the same sites.
class T {
  x: f64 = 0
  n: i32 = 0
  o: number = 0
  set fx(v: number) { this.x = v }
  set fn(v: number) { this.n = v }
  set fo(v: number) { this.o = v }
  set gx(v: f64) { this.x = v }
}
const log: string[] = []
const values: any[] = [1, 2.5, -0, 2 ** 31 + 0.5, -7, "7", true, null, undefined, NaN, { valueOf() { log.push("valueOf"); return 4.5 } }]
const plain = new T()
const left: any = new T()
left.extra = 1
for (let k = 0; k < 2; k++) {
  for (const t of [plain, left] as any[]) {
    const out: string[] = []
    for (const val of values) {
      t.fx = val
      t.fn = val
      t.fo = val
      const a = t.x, b = t.n, c = t.o
      t.gx = val
      const z = (u: any) => (Object.is(u, -0) ? "-0" : String(u))
      out.push(z(a) + "|" + typeof a + "|" + z(b) + "|" + typeof b + "|" + z(c) + "|" + z(t.x))
    }
    print(out.join(" "))
  }
}
print(log.length)
