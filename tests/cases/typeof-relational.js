// `typeof x` against a string by < > <= >=: the strings are compared (a minifier writes
// `typeof x > "u"` for `=== "undefined"`); only the equalities are a test of the type.
const o = {}
const n = 1
function f(v) {
  const out = []
  if (typeof v > "u") out.push("gt")
  if (typeof v < "u") out.push("lt")
  if (typeof v >= "object") out.push("ge-object")
  if (typeof v <= "number") out.push("le-number")
  if ("u" < typeof v) out.push("rev-gt")
  out.push(typeof v > "u", typeof v < "o", typeof v >= "string", typeof v <= "a")
  out.push(typeof v === "object", typeof v !== "object", typeof v == "number", typeof v != "number")
  return out.join(" ")
}
for (const v of [o, n, "s", undefined, null, true, f, Symbol(), 1n]) console.log(typeof v + ":", f(v))
console.log(typeof missing > "u", typeof Math > "u", typeof missing > "u" ? void 0 : 1, typeof Math > "u" ? void 0 : typeof Math)
let i = 0
while (typeof o > "u") if (++i > 3) break
console.log(i)
