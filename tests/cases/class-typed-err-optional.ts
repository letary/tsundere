// @error: the field `r` is declared i32: a typed field cannot be optional
// A typed field of an ordinary class (docs/language.md, "Typed fields") is always a number of its
// kind: it cannot be optional (`number` can: a hint).
class P {
  x: f64 = 0
  r?: i32 = 1
  s?: number
}
print(new P().x)
