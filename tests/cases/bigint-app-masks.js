// The BigInt code of a published app that made the engine refuse it: interest masks of up to 64
// bits built with `|` and `<<`, tested with `&`, toggled with `^=` and `& ~`, read back from a hex
// text and written to one. Minified as the bundle has it.
const iE = [["art", "Art", [0, 1, 8, 9]], ["walk-coffee", "Walks", [7, 9, 10]], ["active", "Active", [2, 3, 4, 11]], ["edge", "Edge", [62, 63]]];
const iO = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m"];
const iM = (e) => /^0x[0-9a-f]{16}$/i.test(e ?? "") ? BigInt(e) : 0n;
let M = 0n;
function presets() {
  return iE.map(([t, r, i]) => {
    const n = i.reduce((e, t) => e | 1n << BigInt(t), 0n), s = (M & n) === n;
    return [(s ? "+ " : "") + r, n, s];
  });
}
for (const [label, n, s] of presets()) {
  print(label, n, s);
  M = s ? M & ~n : M | n;
}
print("M", M, M.toString(16), "0x" + M.toString(16).padStart(16, "0"));
for (const [label, n, s] of presets()) {
  print(label, s);
  M = s ? M & ~n : M | n;
}
print("M", M);
iO.forEach((t, r) => {
  const i = 1n << BigInt(r);
  print(t, M & i ? "on" : "off");
  if (r % 3 === 0) M ^= i;
});
print("M", M, (M & 1n << 9n) !== 0n);
const tests = [[0, /art/i], [7, /coffee/i], [8, /theat/i], [12, /cinema/i], [63, /edge/i]];
for (const text of ["art and coffee", "the theater", "nothing", "edge of cinema"]) {
  const a = tests.reduce((e, [t, r]) => (r.test(text) ? e | 1n << BigInt(t) : e), 0n);
  const mask = a ? { interest_mask: "0x" + a.toString(16).padStart(16, "0") } : void 0;
  const l = iM(mask?.interest_mask);
  const d = iO.filter((e, t) => (l & 1n << BigInt(t)) !== 0n);
  print(text, mask?.interest_mask, l, d.join(""), l === a, typeof l);
}
print(iM("0xFFFFFFFFFFFFFFFF"), iM("0x8000000000000000") >> 63n, iM("nope"), iM(undefined));
