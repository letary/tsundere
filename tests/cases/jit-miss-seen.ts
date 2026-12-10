// A parameter declared a class or an array (`V | number[]`): the compiler's guess is the class,
// and the read's miss is the access as written. What comes decides how compiled code holds it
// (docs/jit.md, "Guesses and exits"): a miss the interpreter took before the function was
// compiled is compiled with it; one that compiled code meets later is left at, counted, and
// compiled once the exits are too many.
// @jit: put, add
class V {
  x: f64 = 0
  y: f64 = 0
  z: f64 = 0
  constructor(x: f64, y: f64, z: f64) {
    this.x = x
    this.y = y
    this.z = z
  }
}
type VLike = V | number[]

class N {
  px: f64 = 0
  py: f64 = 0
  pz: f64 = 0
  put(v: VLike) {
    this.px = (v as V).x ?? (v as number[])[0]!
    this.py = (v as V).y ?? (v as number[])[1]!
    this.pz = (v as V).z ?? (v as number[])[2]!
  }
  // Instances alone while it is compiled; arrays, and what is neither, come after.
  add(v: VLike) {
    this.px += (v as V).x ?? (v as number[])[0]!
    this.pz += (v as V).z ?? (v as number[])[2]!
  }
}

const n = new N()
const inst = new V(1, 2, 3)
const raw = [4, 5, 6]

// Both kinds from the first call.
let s = 0
for (let i = 0; i < 400; i++) {
  n.put(i & 1 ? inst : raw)
  s += n.px + n.py * 2 + n.pz * 3
}
console.log(s, n.px, n.py, n.pz)

// One kind, then the other, then both.
for (let i = 0; i < 300; i++) n.add(inst)
console.log(n.px, n.pz)
for (let i = 0; i < 300; i++) n.add(raw)
console.log(n.px, n.pz)
for (let i = 0; i < 300; i++) n.add(i % 3 ? inst : raw)
console.log(n.px, n.pz)

// What is neither: a short array (a hole is NaN in a number field), an object with one member.
n.put([7] as number[])
console.log(n.px, n.py, n.pz)
n.put({ x: 9 } as unknown as V)
console.log(n.px, n.py, n.pz)
n.put(inst)
console.log(n.px, n.py, n.pz)
