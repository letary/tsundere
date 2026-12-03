// Regular expressions as applications use them: a source text tokenized with a sticky regex and
// again with a global one (an exec loop each), `replace` with a function (escaping, case
// conversion), `split` on a pattern, `test` in a loop over many short strings, and `match` with g.
function makeSource(n) {
  const lines = [];
  let seed = 7;
  for (let i = 0; i < n; i++) {
    seed = (seed * 1103515245 + 12345) & 0x7fffffff;
    const v = "v" + (seed % 97);
    lines.push(`let ${v} = (${seed % 1000} + count_${i % 13}) * 2.5; // note ${i}`);
    if (i % 5 === 0) lines.push(`if (${v} >= 10 && "str ${i}" != name) { call(${v}, 'x'); }`);
  }
  return lines.join("\n");
}

function tokenizeSticky(src) {
  const re = /\s+|\/\/[^\n]*|(\d+(?:\.\d+)?)|([A-Za-z_$][\w$]*)|("[^"]*"|'[^']*')|(>=|<=|==|!=|&&|\|\||[-+*\/=<>!(){};,])/y;
  let numbers = 0, idents = 0, strings = 0, ops = 0;
  let at = 0;
  while (at < src.length) {
    re.lastIndex = at;
    const m = re.exec(src);
    if (m === null) break;
    if (m[1] !== undefined) numbers++;
    else if (m[2] !== undefined) idents++;
    else if (m[3] !== undefined) strings++;
    else if (m[4] !== undefined) ops++;
    at = re.lastIndex;
  }
  return numbers * 1 + idents * 3 + strings * 7 + ops * 11;
}

function tokenizeGlobal(src) {
  const re = /(\d+(?:\.\d+)?)|([A-Za-z_$][\w$]*)/g;
  let sum = 0;
  let m;
  while ((m = re.exec(src)) !== null) {
    sum += m[1] !== undefined ? m[1].length : m[2].length * 2;
  }
  return sum;
}

function escapeAll(src) {
  const map = { "<": "&lt;", ">": "&gt;", "&": "&amp;", '"': "&quot;", "'": "&#39;" };
  const html = src.replace(/[<>&"']/g, (c) => map[c]);
  const snake = src.replace(/count_(\d+)/g, (m, d) => "COUNT" + d);
  return html.length + snake.length;
}

function splitAll(src) {
  let n = 0;
  const lines = src.split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    n += lines[i].split(/[\s,;()]+/).length;
  }
  return n;
}

function testMany(src) {
  const lines = src.split("\n");
  const isDecl = /^let\s+[a-z]\w*\s*=/;
  const hasCall = /\bcall\(/;
  const email = /^[\w.+-]+@[\w-]+\.[\w.]+$/;
  let n = 0;
  for (let i = 0; i < lines.length; i++) {
    if (isDecl.test(lines[i])) n += 1;
    if (hasCall.test(lines[i])) n += 2;
    if (email.test("user" + i + "@example.com")) n += 3;
  }
  return n;
}

function matchAllNumbers(src) {
  const all = src.match(/\d+/g);
  let sum = 0;
  for (let i = 0; i < all.length; i++) sum += all[i].length;
  return sum + all.length;
}

function main() {
  let checksum = 0;
  for (let round = 0; round < 6; round++) {
    const src = makeSource(1500 + round);
    checksum += tokenizeSticky(src);
    checksum += tokenizeGlobal(src);
    checksum += escapeAll(src);
    checksum += splitAll(src);
    checksum += testMany(src);
    checksum += matchAllNumbers(src);
  }
  return checksum;
}
