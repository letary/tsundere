// An argument of a typed function's call that is no number of the parameter's type is converted
// as the parameter's gate converts it (`f64(x)`, `i32(x)`), as a method's parameter is at its entry:
// the caller writes no gate.
function scale(v: f64, k: f64): f64 { return v * k }
function pick(i: i32): i32 { return i32(i + 1) }
const arr: number[] = [1.5, 2]
const o: { s: any } = { s: "5" }
function g(q: any, u?: number): number { return scale(q, 2) + scale(arr[0]!, 2) + scale(u as number, 0) }
console.log(scale(arr[1]!, 3), scale(o.s, 2), g("4"), g(undefined, 1))
console.log(pick(3), pick(arr[0]!), pick(o.s), pick(scale(1.25, 2)))
