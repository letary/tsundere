// @jit: norm, shift
// An object literal made in its type's typed layout (docs/objects.md, "Literal layouts") that
// leaves it: a property added, one deleted (a number's or another), a new prototype, frozen,
// sealed, closed, a property made an accessor or read-only, the object made a prototype, spread
// into another. None of it is refused: the object becomes an ordinary one, and the typed code that
// reads and writes it (its guards miss) takes the generic paths, as the text does; a store into it
// converts nothing any more. Literals that are not made in the layout (a spread, a computed key, an
// accessor, `__proto__`) are ordinary objects from the start. Every result is the untyped text's.
type P = { x: f64; y: f64; n: i32; tag: string }

function norm(p: P): number { return p.x * p.x + p.y * p.y + p.n }
function shift(p: P, d: f64): void {
  p.x = p.x + d
  p.n = p.n + 1
}
function run(p: P): string {
  let s = 0
  for (let i = 0; i < 100; i++) {
    shift(p, 0.5)
    s += norm(p)
  }
  return s + " " + p.x + " " + p.n
}
function fresh(): P { return { x: 1, y: 2, n: 3, tag: "p" } }
print("fresh", run(fresh()), run(fresh()))

const added = fresh() as any
added.more = 1
print("added", run(added), Object.keys(added).join())

const gone = fresh() as any
delete gone.y
print("deleted y", run(gone), "y" in gone, Object.keys(gone).join())
const goneTag = fresh() as any
delete goneTag.tag
print("deleted tag", run(goneTag), Object.keys(goneTag).join())

const moved = fresh() as any
Object.setPrototypeOf(moved, { extra() { return 1 } })
print("new prototype", run(moved), moved.extra())

const frozen = Object.freeze(fresh())
try { run(frozen) } catch (e) { print("frozen", (e as Error).constructor.name, frozen.x, norm(frozen)) }
const sealed = Object.seal(fresh())
print("sealed", run(sealed), Object.isSealed(sealed))
const closed = Object.preventExtensions(fresh())
print("closed", run(closed), Object.isExtensible(closed))

const accessor = fresh() as any
let reads = 0
Object.defineProperty(accessor, "x", { get() { reads++; return 4 }, set(v: number) { reads += 100 }, configurable: true })
print("accessor", run(accessor), reads)
const readOnly = fresh() as any
Object.defineProperty(readOnly, "y", { writable: false })
try { readOnly.y = 5 } catch (e) { print("read-only", (e as Error).constructor.name) }
print("read-only", run(readOnly))
const hidden = fresh() as any
Object.defineProperty(hidden, "n", { enumerable: false })
print("hidden", run(hidden), Object.keys(hidden).join())

const proto = fresh()
const child = Object.create(proto)
print("a prototype", run(proto), child.x, norm(child))

const copy: P = { ...fresh(), tag: "copy" }
print("spread", run(copy), Object.keys(copy).join())

// Off its layout, a store is the text's: a string stays a string, and the typed code that writes
// it misses its guards and runs as written.
const loose = fresh() as any
loose.extra = true
loose.x = "2"
loose.n = "5"
shift(loose, 0.5)
shift(loose, 0.5)
print("strings", loose.x, loose.n, typeof loose.x, typeof loose.n)

// Literals of the type that are not made in its layout: an ordinary object each, whatever is
// stored into it later.
const key = "y"
const computed: P = { x: 1, [key]: 2, n: 3, tag: "c" } as P
const getter: P = { get x() { return 1 }, y: 2, n: 3, tag: "g" }
const withProto: P = { __proto__: { z: 1 }, x: 1, y: 2, n: 3, tag: "w" } as P
const spread: P = { x: 1, ...{ y: 2, n: 3 }, tag: "s" }
for (const o of [computed, getter, withProto, spread]) {
  ;(o as any).n = "7"
  print(o.tag, typeof o.n, o.n, Object.keys(o).join())
}
