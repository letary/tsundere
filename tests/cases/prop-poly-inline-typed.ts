// @engine: a typed field holds a number of its kind (docs/language.md, "Typed fields"): what a store puts there is converted, where node keeps the value as it is
// A write site of several shapes whose first form was a typed field's store (`SetPropNum`: its
// slot in C, its shape in the words an inline entry would take): as a poly site it keeps no inline
// entry for a typed layout's field (the shared cache has no answer for one either), so every
// store there still converts; an ordinary object's own slot at the same site is kept and written
// as it is. The read site of the same receivers reads numbers of the field's kind.
class A {
  x: f64 = 0
  n: i32 = 0
}
class B {
  pad: f64 = 1
  x: f64 = 0
  n: i32 = 0
}
const plain: any = { x: 0, n: 0 }
const other: any = { q: 1, x: 0, n: 0 }
const os: any[] = [new A(), new B(), plain, other]
function store(o: any, v: any): void {
  o.x = v
  o.n = v
}
function show(o: any): string {
  const x = o.x, n = o.n
  return String(x) + ":" + typeof x + "|" + String(n) + ":" + typeof n
}
const values: any[] = [1, 2.75, "3.5", -1.5, true, { valueOf() { return 7.25 } }]
for (const v of values) {
  for (let k = 0; k < 2; k++) for (const o of os) store(o, v)
  print(os.map(show).join(" "))
}
