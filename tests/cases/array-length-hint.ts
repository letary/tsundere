// `a.length` of a place declared an array or a tuple (`Hint::Array`: any elements) is read as an
// int32 (`GetLenW`), its miss the read as written and `| 0`. An array of any kind and a typed
// array hit; a string that a union lets in misses and its length is the same number. The last
// line goes around TypeScript (an object with a fraction for a length): the declaration is
// trusted, so the loop sees 2 where the text sees 2.5.
function count(list: unknown[]): number {
  let n = 0
  for (let i = 0; i < list.length; i++) if (list[i]) n++
  return n
}
function last(list: readonly string[] | string): string {
  const n = list.length
  return n > 0 ? list[n - 1] + ":" + n : "none"
}
function pair(p: [number, string]): number {
  return p.length * 10 + p[0]
}
function grows(list: number[]): number {
  let s = 0
  for (let i = 0; i < list.length; i++) {
    if (list.length < 6) list.push(i)
    s += list[i]
  }
  return s
}
const holes: unknown[] = [1, , 3]
holes[9] = 1
const out: unknown[] = [
  count([]), count([0, 1, "a", null]), count(holes), count(new Array(5)),
  count(new Float32Array([1, 0, 2]) as unknown as unknown[]),
  last(["a", "b"]), last("xyz"), last([]), last(""),
  pair([4, "x"]), grows([1, 2]),
  count({ length: 2.5, 0: 1, 1: 1, 2: 1 } as unknown as unknown[]),
]
console.log(out.join(" "))
