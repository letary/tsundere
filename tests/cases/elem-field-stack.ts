// @engine: the text of a stack is this engine's (`at name (file:line:column)`, the column in bytes, no message line), not V8's.
// @skip(inline): an inlined body is no frame: its error's stack lists its caller at the call (docs/language.md, "Inlined calls")
// The errors of an element's field read in one instruction (`GetElemFN`, `GetElemFNI`) name the
// statement of the read, as the element's read and the field's did as two instructions: a
// missing element, a null one, a getter on the element that throws, a field's `valueOf` that
// throws; interpreted and compiled alike (the loop runs the reads until the function is compiled).
type f64 = number;

class P {
  x: f64 = 0;
  constructor(x: f64) {
    this.x = x;
  }
}
const frames = (e: unknown): string =>
  String((e as Error).message) +
  " | " +
  String((e as Error).stack)
    .split("\n")
    .map((l) => l.trim().replace(/\(.*[\\/]/, "(").replace(/^at .*[\\/]/, "at "))
    .join(" ");
function at(a: P[], i: number): f64 {
  let s: f64 = 1;
  s *= a[i].x;
  return s;
}
function second(a: P[]): f64 {
  let s: f64 = 1;
  s *= a[1].x;
  return s;
}
const ps = [new P(2), new P(3)];
const bad: P[] = [
  undefined as unknown as P,
  null as unknown as P,
  { get x(): f64 { throw new RangeError("from the getter"); } } as P,
  { x: { valueOf: () => { throw new TypeError("from valueOf"); } } } as unknown as P,
];
for (const round of [1, 2]) {
  let s = 0;
  for (let k = 0; k < 200; k++) s += at(ps, k & 1) + second(ps);
  print("round", round, s);
  for (const b of bad) {
    try { at([b], 0); } catch (e) { print(frames(e)); }
    try { second([ps[0], b]); } catch (e) { print(frames(e)); }
  }
  try { at(ps, 2); } catch (e) { print(frames(e)); }
}
