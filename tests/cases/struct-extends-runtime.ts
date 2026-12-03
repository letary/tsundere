// @engine: a struct class cannot be extended: where the build does not see it, making the subclass throws (node makes one)
// A heritage the build cannot tell is a struct class: the class is refused when it is made.
class V implements Struct {
  x: f64 = 1
}
const id = (c: any) => c
try {
  class W extends id(V) {}
  print("made", new W().x)
} catch (e) {
  print("TypeError", e instanceof TypeError, (e as Error).message)
}
// A struct class with private members is one (an internal key keeps its shape a struct's).
class P implements Struct {
  #secret = 5
  x: f64 = 2
  #twice() { return this.x * 2 }
  get(): number { return this.#secret + this.#twice() }
}
const p = new P()
;(p as any).x = "3"
print(p.get(), typeof p.x)
