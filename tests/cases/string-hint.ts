// A place declared `string` (`Hint::String`): its `length` is read as an int32 (`GetLenW`, a
// string's length in units) and `s.charCodeAt(i)` as a number, so a hash loop is typed with no
// other declaration. The last two lines go around TypeScript (an object passed for the string):
// the declaration is trusted, so a length of 2.5 is read as 2 (33, where the text gives 1026);
// a method's "7" is the number the subtraction makes of it either way.
function hash(s: string): number {
  let h = 0
  for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) | 0
  return h
}
function ends(s: string | undefined): string {
  if (s === undefined) return "none"
  const n = s.length
  return n + ":" + (n > 0 ? s.charCodeAt(n - 1) : -1) + ":" + s.charCodeAt(n)
}
function digits(s: string): number {
  let v = 0
  for (let i = 0; i < s.length; i++) v = v * 10 + (s.charCodeAt(i) - 48)
  return v
}
const out: unknown[] = [
  hash(""), hash("hello"), hash("aя\u{1F600}z"), hash("x".repeat(500)),
  ends("ab"), ends(""), ends(undefined), ends("я￿"),
  digits("0"), digits("12345"), digits("9007199254740993"),
  hash({ length: 2.5, charCodeAt: (i: number) => i + 1 } as unknown as string),
  digits({ length: 1, charCodeAt: () => "7" } as unknown as string),
]
console.log(out.join(" "))
