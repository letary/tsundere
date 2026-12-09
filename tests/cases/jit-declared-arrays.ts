// An element's read or write whose receiver is declared a typed array of one element type is
// compiled for that array (one test, one load or store) and leaves for anything else; a function
// that leaves there again is compiled again with the general read. The results are the same for
// the declared array, another typed array, a plain array, an index past the end, a value that is
// no number, before and after.
function sum(a: Float32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]!; return s }
function pick(a: Uint8Array, i: number): number { return a[a[i]! + 1]! }
function fill(a: Uint16Array, n: number, v: number): void { for (let i = 0; i < n; i++) a[i] = v + i }
function put(a: Int16Array, i: number, v: any): void { a[i] = v }
function wide(a: Uint32Array, i: number): number { return a[i]! + 1 }
const f32 = new Float32Array([1.5, 2.5, -3]), u8 = new Uint8Array([1, 2, 0, 200]), u16 = new Uint16Array(4)
const i16 = new Int16Array(3), u32 = new Uint32Array([4294967295, 7])
const out: (number | string)[] = []
for (let k = 0; k < 6; k++) {
  out.push(sum(f32, 3), sum(f32, 4), sum([1, 2, 3] as unknown as Float32Array, 3), sum(new Float64Array([0.1, 0.2]) as unknown as Float32Array, 2))
  out.push(pick(u8, 0), pick(u8, 3), pick([0, 5, 9] as unknown as Uint8Array, 0))
  fill(u16, 4, 65534); out.push(u16.join())
  fill([0, 0] as unknown as Uint16Array, 2, 1.5)
  put(i16, 0, 70000); put(i16, 1, -1.9); put(i16, 2, "12"); put(i16, 5, 1); put(i16, 1, k % 2 ? undefined : 3.7); out.push(i16.join())
  out.push(wide(u32, 0), wide(u32, 1), String(wide(u32, 2)))
}
print(out.join(" "))
