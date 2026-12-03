// Building strings piece by piece: a long string from many short `+=` appends (literals, numbers,
// template literals), and a few hundred medium ones built the same way and joined by `+=`.
function buildLong(n, seed) {
  let s = "";
  for (let i = 0; i < n; i++) {
    seed = (seed * 1103515245 + 12345) & 0x7fffffff;
    const k = i % 4;
    if (k === 0) s += "ab";
    else if (k === 1) s += seed % 100;
    else if (k === 2) s += `<${seed % 7}>`;
    else s += ", ";
  }
  return s;
}

function buildLine(k) {
  let line = "";
  for (let j = 0; j < 40; j++) line += String.fromCharCode(97 + ((k + j) % 26));
  return `${k}:${line};`;
}

function main() {
  let checksum = 0;
  for (let round = 0; round < 10; round++) {
    const s = buildLong(20000, round + 1);
    checksum += s.length + s.charCodeAt(s.length >> 1);
    const lines = [];
    for (let k = 0; k < 300; k++) lines.push(buildLine(k + round));
    let joined = "";
    for (const l of lines) joined += l + "\n";
    checksum += joined.length + joined.charCodeAt(joined.length - 7);
  }
  return checksum;
}
