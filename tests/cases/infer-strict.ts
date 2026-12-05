// @engine: a converted read of an inferred local converts a value that is no number earlier than the text would (docs/language.md, "Inference"): the deviations from JS a program that lies to its types meets
// The one accepted deviation of inference: on a miss, a guarded read whose value flows into an
// inferred local converts it (`+x`) at the read. A value that is no number in a place declared
// to hold numbers, which only a program that lied to TypeScript puts there, is converted earlier
// than the text converts it. The untyped text (node) prints, line by line: "51 51", "ab",
// "get p, get q, valueOf p, valueOf q, sum" then 3, and 6 for the string's average.

class P implements Struct {
  x: f64
  constructor(x: number) {
    this.x = x
  }
}

function plus1(p: P): string {
  const x = p.x
  const y = p.x + 1
  return (x + 1) + " " + y
}

function cat(p: P, q: P): number {
  const d = p.x + q.x
  return d
}

const log: string[] = []
function order(p: P, q: P): number {
  const s = p.x + q.x
  log.push("sum")
  return s
}

function avg(a: f64[]): number {
  let s = 0
  const n = a.length
  for (let i = 0; i < n; i++) s += a[i]
  return s / n
}

print(plus1({ x: "5" } as any))
print(cat({ x: "a" } as any, { x: "b" } as any))
const r = order(
  { get x() { return log.push("get p"), { valueOf: () => (log.push("valueOf p"), 1) } } } as any,
  { get x() { return log.push("get q"), { valueOf: () => (log.push("valueOf q"), 2) } } } as any,
)
print(log.join(", "), r)
print(avg("12" as any))
