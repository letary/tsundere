// Relational operators on two strings compare UTF-16 code units (a prefix first); `===` /
// `!==` compare contents. A string against a number (or null / undefined / a boolean) compares
// as numbers. Checked as values, as conditions and with a constant on either side.
const a = "apple";
const b = "banana";
print(a < b, a > b, a <= b, a >= b, b < a, b > a, a < a, a <= a, a >= a, a > a);
print("" < "a", "a" < "", "" <= "", "ab" < "abc", "abc" < "ab", "abc" <= "abd", "B" < "a", "a" < "B");
print("Z" < "a", "10" < "9", "10" < "2", "100" > "11", "é" > "z", "日" > "é", "é" < "😀");
// A surrogate (0xD800..) is below U+E000..U+FFFF: an astral character sorts before them.
print("￿" > "😀", "" > "\u{10000}", "퟿" < "\u{10000}");
print("abc" === "abc", "abc" !== "abc", "abc" === "abd", "abc" === "ab", "a" + "bc" === "abc");
print("1" === 1, 1 === "1", "1" !== 1, "" === 0, "" === null, "undefined" === undefined, "" === "");
// String and number: as numbers.
print("10" < 9, "10" > 9, "abc" < 1, "abc" >= 1, " 5 " < 6, "0x10" > 15, "" < 1, "" >= 0);
print(1 < "2", 3 <= "3", 4 > "3.5", 5 >= "1e1", null < "1", undefined < "1", true < "2", false >= "");
let r = 0;
if (a < b) r += 1;
if (a > b) r += 2;
if ("x" === "x") r += 4;
if ("x" !== "y") r += 8;
if (!(b <= a)) r += 16;
if ("10" < 9) r += 32;
print(r);
// Sort with string comparisons (insertion sort).
const words = ["pear", "Apple", "fig", "banana", "apple", "", "Fig", "日本", "é"];
for (let i = 1; i < words.length; i++) {
  const w = words[i];
  let j = i - 1;
  while (j >= 0 && words[j] > w) {
    words[j + 1] = words[j];
    j--;
  }
  words[j + 1] = w;
}
print(words);
let count = 0;
for (let i = 0; i < words.length; i++) if (words[i] === "apple") count++;
print(count);
