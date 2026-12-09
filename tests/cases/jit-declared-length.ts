// @jit: strW, strP, arrW, arrP, denseF, denseW, typedW, typedP, guarded
// A `length` whose receiver is declared an array, a typed array or a string is compiled for that
// one (one test, one load) and leaves for anything else; a function that leaves there again is
// compiled again with the general read. Both forms of the read: `GetLenW` (an int32 compared or
// summed) and `GetProp` (the value as it is). The results are the same for the declared kind,
// another kind passed in its place (an array for a string, a string for an array, a plain array
// for a typed one, an object with a `length` of its own, undefined and null), before and after.
type f64 = number
type i32 = number
function strW(s: string): number { let n = 0; for (let i = 0; i < 3; i++) n += s.length; return n }
function strP(s: string): unknown[] { const out: unknown[] = []; for (let i = 0; i < 2; i++) out.push(s.length); return out }
function arrW(a: number[]): number { let n = 0; for (let i = 0; i < a.length; i++) n += i; return n }
function arrP(a: string[]): unknown[] { const out: unknown[] = []; for (let i = 0; i < 2; i++) out.push(a.length); return out }
function denseF(a: f64[]): number { let n = 0; for (let i = 0; i < a.length; i++) n += a[i]!; return n }
function denseW(a: i32[]): unknown[] { const out: unknown[] = []; for (let i = 0; i < 2; i++) out.push(a.length); return out }
function typedW(a: Uint8Array): number { let n = 0; for (let i = 0; i < a.length; i++) n += a[i]!; return n }
function typedP(a: Float64Array): unknown[] { const out: unknown[] = []; for (let i = 0; i < 2; i++) out.push(a.length); return out }
function guarded(s: string): string { try { let n = 0; for (let i = 0; i < 2; i++) n += s.length; return String(n) } catch (e) { return (e as Error).constructor.name } }
const sparse: number[] = []; sparse[5] = 1
const like = { length: 7 }
const pair = { length: 2, 0: 5, 1: 6 }
const out: unknown[] = []
for (let k = 0; k < 6; k++) {
  out.push(strW("abcd"), strW(""), strW([1, 2] as unknown as string), strW(like as unknown as string))
  out.push(strP("héllo").join(), strP(new Int16Array(3) as unknown as string).join(), strP(like as unknown as string).join())
  out.push(arrW([1, 2, 3]), arrW(sparse), arrW("xyz" as unknown as number[]), arrW(new Uint8Array(4) as unknown as number[]))
  out.push(arrP(["a", "b"]).join(), arrP("pq" as unknown as string[]).join(), arrP(like as unknown as string[]).join())
  out.push(denseF([1.5, 2.5]), denseF([1, 2, 3] as f64[]), denseF(new Float32Array([0.5, 0.25]) as unknown as f64[]))
  out.push(denseW([1, 2, 3]).join(), denseW("s" as unknown as i32[]).join())
  out.push(typedW(new Uint8Array([1, 2, 3])), typedW([4, 5] as unknown as Uint8Array), typedW(pair as unknown as Uint8Array))
  out.push(typedP(new Float64Array(5)).join(), typedP(new Uint8Array(2) as unknown as Float64Array).join(), typedP([1] as unknown as Float64Array).join())
  out.push(guarded("xy"), guarded(undefined as unknown as string), guarded(null as unknown as string), guarded(like as unknown as string))
}
print(out.join(" "))
