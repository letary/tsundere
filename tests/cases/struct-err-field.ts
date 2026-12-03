// @error: the field `name` of a struct class is declared f64 or i32
// Every field of a struct class is a number of one kind.
class V implements Struct {
  x: f64 = 0
  name: string = ""
}
print(new V().x)
