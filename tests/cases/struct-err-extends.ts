// @error: a struct class cannot extend another class
// A struct class has one shape for its instances: it extends nothing.
class Base {}
class V extends Base implements Struct {
  x: f64 = 0
}
print(new V().x)
