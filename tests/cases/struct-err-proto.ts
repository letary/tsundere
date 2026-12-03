// @error: a struct class's prototype is closed
// No method of a struct class is replaced or added, where the build sees it (else a TypeError).
class V implements Struct {
  x: f64 = 0
  get(): number { return this.x }
}
V.prototype.get = function () { return 1 }
print(new V().get())
