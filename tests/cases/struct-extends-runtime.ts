// @engine: a typed field converts what is stored into it (docs/language.md, "Typed fields"), where node keeps the string
// A former class with typed fields (`implements Struct` is an interface's name, nothing more) is an ordinary
// class: extended where the build cannot tell (a heritage that is a call), its subclass's
// instance has the fields of both, typed where they are declared so. A class with private members
// keeps its layout (an internal key keeps the kinds).
class V implements Struct {
  x: f64 = 1
}
const id = (c: any) => c
class W extends id(V) {
  y: f64 = 2
}
const w: any = new W()
print("made", w.x, w.y, w instanceof V, Object.keys(w).join())
w.x = "7"
print(w.x, typeof w.x)
class P implements Struct {
  #secret = 5
  x: f64 = 2
  #twice() { return this.x * 2 }
  get(): number { return this.#secret + this.#twice() }
}
const p = new P()
;(p as any).x = "3"
print(p.get(), typeof p.x)
