// console.log of a struct class's instance and of dense arrays: what node prints of the same
// objects (an instance by its class, its fields in their order; a dense array as an array).
class V implements Struct {
  x: f64 = 0
  y: f64 = 0
  n: i32 = 0
  constructor(x: number, y: number) { this.x = x; this.y = y }
}
const xs: f64[] = [1, 2.5, 3]
const ns: i32[] = [7, -1]
console.log(new V(1, 2.5), [new V(3, 4)], xs, { xs }, ns)
console.log(new Float32Array([0.5, 1.5]), new Int32Array(10).map((_, i) => i * i))
