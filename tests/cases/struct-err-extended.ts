// @error: a struct class cannot be extended
// Nor is it extended, where the build sees it (else `new` of the subclass throws: struct-extends-runtime).
class V implements Struct {
  x: f64 = 0
}
class W extends V {}
print(new W().x)
