// @jit: norm, shift
// An instance of a class with typed fields that leaves its layout (docs/language.md, "Typed
// fields"): a property added, a field deleted (a number's or another), a new prototype, frozen,
// sealed, closed, a field made an accessor or read-only, the instance made a prototype. None of it
// is refused: the object becomes an ordinary one, and the typed code that reads and writes it
// (its guards miss) takes the generic paths, as the text does; a store into it converts nothing
// any more. Every result is the untyped text's.
class P {
  x: f64 = 1
  y: f64 = 2
  n: i32 = 3
  tag = "p"
  norm(): number { return this.x * this.x + this.y * this.y + this.n }
  shift(d: f64): void {
    this.x = this.x + d
    this.n = this.n + 1
  }
}
function run(p: P): string {
  let s = 0
  for (let i = 0; i < 100; i++) {
    p.shift(0.5)
    s += p.norm()
  }
  return s + " " + p.x + " " + p.n
}
const fresh = new P()
print("fresh", run(fresh), run(new P()))

const added = new P() as any
added.more = 1
print("added", run(added), Object.keys(added).join())

const gone = new P() as any
delete gone.y
print("deleted y", run(gone), "y" in gone, Object.keys(gone).join())
const goneTag = new P() as any
delete goneTag.tag
print("deleted tag", run(goneTag), Object.keys(goneTag).join())

class Q { y = 10; extra(): number { return 1 } }
const moved = new P() as any
Object.setPrototypeOf(moved, Q.prototype)
moved.norm = P.prototype.norm
moved.shift = P.prototype.shift
print("new prototype", run(moved), moved.extra())

const frozen = Object.freeze(new P())
try { run(frozen) } catch (e) { print("frozen", (e as Error).constructor.name, frozen.x, frozen.norm()) }
const sealed = Object.seal(new P())
print("sealed", run(sealed), Object.isSealed(sealed))
const closed = Object.preventExtensions(new P())
print("closed", run(closed), Object.isExtensible(closed))

const accessor = new P() as any
let reads = 0
Object.defineProperty(accessor, "x", { get() { reads++; return 4 }, set(v: number) { reads += 100 }, configurable: true })
print("accessor", run(accessor), reads)
const readOnly = new P() as any
Object.defineProperty(readOnly, "y", { writable: false })
try { readOnly.y = 5 } catch (e) { print("read-only", (e as Error).constructor.name) }
print("read-only", run(readOnly))

const proto = new P()
const child = Object.create(proto)
print("a prototype", run(proto), child.x, child.norm())

// Off its layout, a store is the text's: a string stays a string, and the typed code that writes
// it misses its guards and runs as written.
const loose = new P() as any
loose.extra = true
loose.x = "2"
loose.n = "5"
loose.shift(0.5)
loose.shift(0.5)
print("strings", loose.x, loose.n, typeof loose.x, typeof loose.n)
