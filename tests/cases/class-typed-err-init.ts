// @error: the field `y` is declared f64: a typed field has an initialiser
// A typed field (docs/language.md, "Typed fields") has an initialiser: its instance holds a
// number there from its `new`, which the program then defines (`x: f64 = 0`; a former struct
// class's `x: f64;` too). The constructor's assignment is not one.
class P {
  x: f64 = 0
  y: f64
  constructor(y: number) {
    this.y = y
  }
}
print(new P(2).y)
