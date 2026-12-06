// Locals that start as integer literals and meet doubles later, as a bundler leaves a vector's
// fields; integers that stay integers (an index, a product past 2^31 and past 2^53, -0); a local a
// bitwise operator of unknown operands flows into, which may be a BigInt. Every line is node's.
function basis(w: i32, h: i32) {
  const fx = 0, fy = 0, fz = 1
  const ux = 0, uy = 1, uz = 0
  const nx = fy * uz - fz * uy, ny = fz * ux - fx * uz, nz = fx * uy - fy * ux
  const l = Math.sqrt(nx * nx + ny * ny + nz * nz)
  let rx, ry, rz
  if (l > 0) { const k = 1 / l; rx = nx * k; ry = ny * k; rz = nz * k } else { rx = 0; ry = 0; rz = 0 }
  let sum = 0
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const u = (2 * x + 1) / w - 1
      const ox = rx * u, oy = ry * u, oz = rz * u
      const dx = fx + ox, dy = fy + oy, dz = fz + oz
      sum += dx * dx + dy * dy + dz * dz
    }
  }
  return sum
}
// Integers stay integers: an index, a key, a product past 2^31 and past 2^53.
function ints(n: i32) {
  let a = 3, b = 4
  const c = a * b + n, idx = c * 2
  const big = 65536 * 65536 * (n + 1), huge = big * big
  const half: f64 = 0.5
  return [idx, c, [10, 20, 30][a - 2], big, huge, c * half, big * half, (a - 7) * half, 1 / ((a - 3) * half), 1 / (-(a - 3) * half)].join()
}
// A flow that may be a BigInt: the bitwise operators of two BigInts give one.
function maybeBig(p: any, q: any, k: f64) {
  const m = p | q
  const t = typeof m
  try { return t + " " + m * k } catch (e) { return t + " " + (e as Error).constructor.name }
}
function counted(n: i32, k: f64) { let c = 0; for (let i = 0; i < n; i++) c += i * 2; return c * k + c }
console.log(basis(40, 30), ints(5), maybeBig(6, 3, 0.5), maybeBig(6n, 3n, 0.5), counted(10, 0.25))
let s = 0
for (let i = 0; i < 300; i++) s += basis(8, 6) + counted(i & 7, 0.5)
console.log(s, maybeBig(2n ** 70n, 1n, 2))
