// `implements Struct` names an interface, nothing more (the classes with typed fields are gone: docs/language.md,
// "Typed fields"): a class that says it is an ordinary class. It extends another and is extended,
// has fields of any type, a field of it is deleted, its prototype's methods are replaced, its
// instances get properties, as JS does. node blesses it.
interface Struct {}
class Base {
  base = "b"
}
class V extends Base implements Struct {
  x: f64 = 0
  name: string = "v"
  get(): number { return this.x }
}
class W extends V {
  y: f64 = 2
}
const w = new W()
w.x = 3
print(w.get(), w.y, w.name, w.base, Object.keys(w).join())
const any: any = w
delete any.y
any.z = 4
print(Object.keys(w).join(), "y" in w)
V.prototype.get = function () { return -1 }
print(w.get(), new V().get())
