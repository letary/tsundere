// A guard on a declared class that misses in compiled code (jit plan, `cold`): compiled code
// leaves at the miss and the interpreter finishes that call, with the values computed before the
// miss (a sum in a loop, the arguments already made, the first operands of the expression) as they
// were. Legal TypeScript: a plain object of the instance's shape passes for it. The loops make each
// function compiled at its first call; `mix` and `dot` are entered directly from compiled code.
// The guards with a miss as written are `mix`'s: the `new` itself, and a field with a default
// (`c.y ?? 7`, a value); arithmetic on fields is converting reads, whose miss is the
// instruction's own (`sum`, `mix`'s other arguments: a string in a number field is its number).

class Vec3 {
  x: f64 = 0
  y: f64 = 0
  z: f64 = 0
  constructor(x: number, y: number, z: number) {
    this.x = x
    this.y = y
    this.z = z
  }
  dot(o: Vec3): f64 {
    return this.x * o.x + this.y * o.y + this.z * o.z
  }
}

// `c` is read by the second and the third arguments only.
function mix(a: Vec3, b: Vec3, c: Vec3): Vec3 {
  return new Vec3(a.x + b.x * 2, c.y ?? 7, b.z - c.z * a.z + a.y + b.y)
}

function mixes(list: Vec3[], w: Vec3): f64 {
  let s: f64 = 0
  const n: i32 = list.length - 2
  for (let i: i32 = 0; i < n; i++) {
    const m = mix(list[i], list[i + 1], list[i + 2])
    s = s * 0.25 + m.x + m.y * 3 + m.z * 5 + w.x
  }
  return s
}

// The miss comes at the element `at`, with `s` and `i` held by compiled code.
function sum(list: Vec3[], w: Vec3): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < list.length; i++) {
    const v = list[i]
    s = s * 0.5 + v.x * w.x + v.y * w.y + v.z * w.z + i
  }
  return s
}

function dots(list: Vec3[], w: Vec3): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < list.length; i++) s = s + w.dot(list[i]) * (i + 1)
  return s
}

const w = new Vec3(1, 2, 3)
const like = (x: number, y: number, z: number): Vec3 => ({ x, y, z }) as unknown as Vec3
const out: string[] = []
for (let at = -1; at < 6; at++) {
  const list: Vec3[] = []
  for (let i = 0; i < 6; i++) list.push(i === at ? like(i, 0.5, -i) : new Vec3(i, 0.5, -i))
  out.push(at + ":" + sum(list, w) + "," + dots(list, w) + "," + mixes(list, w))
}
// The second operand misses, the first is an instance with typed fields; then a value that is no number at all.
out.push(String(sum([new Vec3(1, 1, 1)], like(2, 3, 4))))
out.push(String(dots([like(1, 1, 1), new Vec3(1, 1, 1)], w)))
out.push(String(sum([like("2" as unknown as number, 0, 0)], w)))
const m = mix(w, like(1, "3" as unknown as number, 2), w)
out.push(m.x + " " + m.y + " " + m.z + " " + (m instanceof Vec3))
console.log(out.join("\n"))
