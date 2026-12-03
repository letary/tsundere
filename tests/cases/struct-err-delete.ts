// @error: a struct's field cannot be deleted
// A field is there for the object's life: a `delete` the build sees is an error, cast or not (at
// run time it is a TypeError).
class V implements Struct {
  x: f64 = 0
  y: f64 = 0
}
function clear(v: V) {
  delete (v as any).y
  delete v.x
}
clear(new V())
