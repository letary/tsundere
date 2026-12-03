// Formatting numbers the way a report does: a right-aligned table with fixed decimals, a
// thousands separator, percentages, file sizes, and money rounded to cents.
const rows = [["apples", 1234.5, 0.12345], ["pears", 87.125, 0.5], ["kiwis", 0.005, 0.0001], ["melons", 1000000, 1], ["figs", -42.75, -0.25]];
function thousands(x) {
  const fixed = Math.abs(x).toFixed(2);
  const dot = fixed.indexOf(".");
  let int = fixed.slice(0, dot);
  let out = "";
  while (int.length > 3) {
    out = "," + int.slice(-3) + out;
    int = int.slice(0, -3);
  }
  return (x < 0 ? "-" : "") + int + out + fixed.slice(dot);
}
print("item".padEnd(8) + "amount".padStart(14) + "share".padStart(9) + "sci".padStart(11));
for (let i = 0; i < rows.length; i++) {
  const r = rows[i];
  print(r[0].padEnd(8) + thousands(r[1]).padStart(14) + ((r[2] * 100).toFixed(1) + "%").padStart(9) + r[1].toExponential(2).padStart(11));
}
function size(bytes) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let u = 0;
  let x = bytes;
  while (x >= 1024 && u < units.length - 1) {
    x /= 1024;
    u++;
  }
  return (u === 0 ? String(x) : x.toPrecision(3)) + " " + units[u];
}
print(size(0), size(1023), size(1024), size(1536), size(1048576 * 5.5), size(123456789012), size(1e15));
let cents = 0;
const prices = [0.1, 0.2, 0.3, 19.99, 4.005, 1.015];
for (let i = 0; i < prices.length; i++) cents += Math.round(prices[i] * 100);
print((cents / 100).toFixed(2), (0.1 + 0.2).toFixed(2), (0.1 + 0.2).toPrecision(17), (1.015).toFixed(2), (4.005 * 100).toFixed(1));
const stats = [3, 1, 4, 1, 5, 9, 2, 6, 5, 3, 5];
let sum = 0;
let sq = 0;
for (let i = 0; i < stats.length; i++) {
  sum += stats[i];
  sq += stats[i] * stats[i];
}
const mean = sum / stats.length;
print("n=" + stats.length, "mean=" + mean.toFixed(3), "sd=" + Math.sqrt(sq / stats.length - mean * mean).toPrecision(4), "max=" + Math.max(3, 1, 4, 1, 5, 9).toFixed(1));
