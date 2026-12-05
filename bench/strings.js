// Text processing: building strings, splitting, case mapping, slicing, an object used as a
// word-count table, and a JSON round trip.
function makeText(n) {
  const words = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa"];
  const parts = [];
  let seed = 12345;
  for (let i = 0; i < n; i++) {
    seed = (seed * 1103515245 + 12345) & 0x7fffffff;
    const w = words[seed % words.length];
    parts.push(i % 7 === 0 ? w.toUpperCase() : w);
    if (i % 11 === 10) parts.push(`n${seed % 100}`);
  }
  return parts.join(" ");
}

function countWords(text) {
  const counts = {};
  const words = text.split(" ");
  for (let i = 0; i < words.length; i++) {
    const w = words[i].toLowerCase();
    counts[w] = (counts[w] ?? 0) + 1;
  }
  return counts;
}

function report(counts) {
  const keys = Object.keys(counts).sort();
  let out = "";
  for (const k of keys) {
    out += `${k.padEnd(10, ".")}${String(counts[k]).padStart(6)}\n`;
  }
  return out;
}

function main() {
  let checksum = 0;
  for (let round = 0; round < 150; round++) {
    const text = makeText(6000 + round);
    const counts = countWords(text);
    const table = report(counts);
    const back = JSON.parse(JSON.stringify(counts));
    checksum += table.length + text.length + Object.keys(back).length;
    checksum += text.indexOf("theta") + text.lastIndexOf("kappa") + table.slice(0, 40).charCodeAt(12);
    if (text.includes("ZETA") && table.startsWith("alpha")) checksum += back.alpha;
  }
  return checksum;
}
