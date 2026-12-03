// A small interpreter: a tokenizer and a recursive-descent evaluator over generated expressions.
// Closures, `switch`, strings indexed by character, arrays of small objects, exceptions.
function tokenize(src) {
  const out = [];
  let i = 0;
  while (i < src.length) {
    const c = src[i];
    switch (c) {
      case " ":
        i++;
        break;
      case "+":
      case "-":
      case "*":
      case "/":
      case "(":
      case ")":
        out.push({ kind: 1, text: c, value: 0 });
        i++;
        break;
      default: {
        let j = i;
        while (j < src.length && src[j] >= "0" && src[j] <= "9") j++;
        if (j === i) throw new SyntaxError("bad character");
        out.push({ kind: 0, text: "", value: Number(src.slice(i, j)) });
        i = j;
      }
    }
  }
  return out;
}

function evaluate(tokens) {
  let pos = 0;
  function atom() {
    const t = tokens[pos++];
    if (t === undefined) throw new SyntaxError("unexpected end");
    if (t.kind === 0) return t.value;
    if (t.text === "(") {
      const v = sum();
      pos++;
      return v;
    }
    if (t.text === "-") return -atom();
    throw new SyntaxError("unexpected token");
  }
  function product() {
    let v = atom();
    for (;;) {
      const t = tokens[pos];
      if (t !== undefined && t.text === "*") {
        pos++;
        v *= atom();
      } else if (t !== undefined && t.text === "/") {
        pos++;
        v /= atom();
      } else return v;
    }
  }
  function sum() {
    let v = product();
    for (;;) {
      const t = tokens[pos];
      if (t !== undefined && t.text === "+") {
        pos++;
        v += product();
      } else if (t !== undefined && t.text === "-") {
        pos++;
        v -= product();
      } else return v;
    }
  }
  return sum();
}

function makeExpr(seed, depth) {
  const n = 1 + (seed % 97);
  if (depth === 0) return String(n);
  const ops = ["+", "-", "*", "/"];
  const op = ops[seed % 4];
  const left = makeExpr((seed * 31 + 7) % 10007, depth - 1);
  const right = makeExpr((seed * 17 + 3) % 10007, depth - 1);
  return seed % 5 === 0 ? `(${left} ${op} ${right})` : `${left} ${op} ${right}`;
}

function main() {
  let total = 0;
  let errors = 0;
  for (let i = 0; i < 12500; i++) {
    let src = makeExpr(i * 13 + 1, 4);
    if (i % 50 === 49) src += " $";
    try {
      const v = evaluate(tokenize(src));
      if (v === v && v !== Infinity && v !== -Infinity) total += v;
    } catch (e) {
      if (e instanceof SyntaxError) errors++;
      else throw e;
    }
  }
  return Math.round(total) + errors;
}
