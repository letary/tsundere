// A BigInt to and from text and numbers: toString in every radix 2..36, StringToBigInt (BigInt(s),
// and what `==` and `<` with a string use), Number(x) rounding to even at 2^53, 2^64 and past the
// largest double, BigInt(number), BigInt.asIntN / asUintN at the widths 0, 1, 2, 31, 32, 63, 64,
// 65, 127, 128, 129 around their edges, in both signs.
const P = (k) => 1n << BigInt(k);
const op = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
const vals = [0n, 1n, -1n, 35n, -36n, 255n, P(31) - 1n, -P(31), P(32), P(53) + 1n, -(P(63) - 1n), P(63), P(64) - 1n, -P(64), P(64) + 1n, 12345678901234567890123456789n, -(P(200) - 1n)];
for (let r = 2; r <= 36; r++) print(r, vals.map((v) => v.toString(r)).join(" "));
print(vals.map((v) => String(v) + "|" + `${v}` + "|" + (v + "")).join(" "));
// (No locale data: below 1000 a locale's text is the decimal one.)
print([0n, 7n, -999n].map((v) => v.toLocaleString()).join(" "));
for (const r of [undefined, 10, "16", 2.9, 1, 37, 0, -2, NaN, Infinity]) print(String(r), op(() => (255n).toString(r)));
// StringToBigInt through BigInt(s).
const texts = ["", " ", "0", "-0", "+12", "-12", " 42 ", "\t\n17\r\n", "0x1F", "0X1f", "0o17", "0O17", "0b101", "0B101", "-0x10", "+0x10", "0x", "0b", "0o8", "0b2",
  "1e3", "1.0", "1.", ".5", "Infinity", "-Infinity", "NaN", "1n", "1_000", "12a", "a12", "  -  5", "00012", "0x00ff", "123456789012345678901234567890",
  "18446744073709551615", "18446744073709551616", "-18446744073709551616", "0xffffffffffffffffffffffffffffffff", " 12 ", "　-7﻿"];
for (const t of texts) print(JSON.stringify(t), op(() => BigInt(t)), op(() => BigInt(t) == t), op(() => 1n == t), op(() => 1n < t), op(() => t > -1n));
// BigInt(x) of other values.
for (const x of [0, -0, 1, -1, 2 ** 53, 2 ** 53 + 2, -(2 ** 64), 1e21, 2 ** 70, 1.7976931348623157e308, 0.5, -1.5, NaN, Infinity, -Infinity,
  true, false, null, undefined, "7", { valueOf: () => 9 }, { valueOf: () => 9n }, { toString: () => "0x10" }, Symbol("s"), [], [5], ["0b11"]]) {
  print(op(() => BigInt(x)));
}
// Number(x): the nearest double, ties to even.
const near = [P(53) - 1n, P(53), P(53) + 1n, P(53) + 2n, P(53) + 3n, P(64) - 1n, P(64) + P(11), P(64) + P(11) + 1n, P(64) + 3n * P(11),
  P(1023) * 3n / 2n, P(1024) - P(970), P(1024) - P(970) - 1n, P(1024), -P(1024), P(2000), 9007199254740993n, -9007199254740995n];
for (const v of near) print(Number(v), Number(-v), +String(v) === Number(v), parseInt(v), parseFloat(v), Number.isInteger(v), Number.isSafeInteger(v));
// asIntN / asUintN.
const widths = [0, 1, 2, 31, 32, 63, 64, 65, 127, 128, 129];
const edges = [0n, 1n, -1n, 2n, -2n, 3n, P(31) - 1n, P(31), -P(31) - 1n, P(32), P(63) - 1n, P(63), -P(63), -P(63) - 1n, P(64) - 1n, P(64), -P(64), P(64) + 1n, P(127), P(128) - 1n, -P(128), P(129) + 7n];
for (const w of widths) {
  print(w, edges.map((v) => BigInt.asIntN(w, v) + "/" + BigInt.asUintN(w, v)).join(" "));
}
print(op(() => BigInt.asIntN(-1, 1n)), op(() => BigInt.asUintN(2 ** 53, 1n)), op(() => BigInt.asIntN(2 ** 53 - 1, -5n)), op(() => BigInt.asUintN(64, 1)), op(() => BigInt.asIntN("8", "255")));
print(op(() => BigInt.asIntN(8.9, 255n)), op(() => BigInt.asUintN(undefined, 255n)), op(() => BigInt.asUintN(NaN, -1n)), op(() => BigInt.asUintN(1, true)));
