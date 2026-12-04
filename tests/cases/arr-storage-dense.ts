// Dense arrays across the storage boundaries (object.rs, "Storage" at `Array`): a literal made
// dense in its own cell, grown out of it into a block of the size classes and then of the system
// allocator, shrunk, made with `new Array(n).fill(0)` (in its cell or not), closed. Numbers only,
// so node prints the same.
function sum(a: f64[]): f64 {
  let s = 0
  for (let i = 0; i < a.length; i++) s += a[i]
  return s
}
const a: f64[] = [1, 2, 3]
print(a.length, sum(a))
for (let i = 0; i < 130; i++) {
  a.push(i * 0.5)
  if (i === 1 || i === 2 || i === 55 || i === 56 || i === 60 || i === 61 || i === 129) print("pushed", a.length, sum(a), a[a.length - 1])
}
a.length = 4
print("cut", a.length, a.join(","))
a.push(7.5, 8.5)
a[a.length] = 9.5
print("again", a.length, a.join(","))
print("splice", a.splice(1, 3, 0.25, 0.75).join(","), a.join(","))
print("shift", a.shift(), a.join(","))
a.unshift(-1, -2, -3)
a.sort((x, y) => x - y)
print("sorted", a.join(","))

const w: i32[] = [9, 8]
for (let i = 0; i < 70; i++) w.push(i)
w.sort((x, y) => x - y)
print("ints", w.length, w.slice(0, 5).join(","), w.slice(-3).join(","))

for (const n of [0, 1, 4, 5, 58, 59, 64, 100]) {
  const z: f64[] = new Array(n).fill(0)
  z.push(1)
  print("zeros", n, z.length, sum(z), z[0], z[n])
}

const m: f64[] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]
const copy: f64[] = m.slice(0)
copy[0] = 100
print("matrix", sum(m), sum(copy), m.map((x) => x * 2).length)
Object.freeze(m)
try {
  m.push(1)
} catch (e) {
  print("frozen:", e.constructor.name)
}
print("still", m.length, sum(m))
