// A module that binds or assigns a `Math` of its own: no constant of it is folded, and a call is
// the call as written (the instruction finds another object in the module's `Math`).
const real = Math
function area(r: number) { return Math.PI * r * r + Math.abs(-r) }
console.log(area(1))
// @ts-ignore
Math = { PI: 3, abs: (x: number) => x * 10 }
console.log(area(1), Math.PI)
// @ts-ignore
Math = real
console.log(area(1))
function shadow(Math: any) { return Math.PI + Math.max(1, 2) }
console.log(shadow({ PI: 1, max: () => 5 }), shadow(real))
