// Labels: break and continue with a label out of nested loops (for, while, do..while, for..of,
// for..in), a labelled block, two labels on one statement, a label on a switch, an unlabelled
// break inside a labelled block (it leaves the loop, not the block), and labelled jumps that cross
// finalizers, which run innermost first.
let s = "";
outer: for (let i = 0; i < 3; i++) {
  for (let j = 0; j < 3; j++) {
    if (j === 1) continue outer;
    if (i === 2) break outer;
    s += i + "" + j + " ";
  }
  s += "never ";
}
print(s.slice(0, s.length - 1));
s = "";
let i = 0;
loop: while (true) {
  i++;
  let j = 0;
  do {
    j++;
    if (j === 2) continue loop;
    if (i === 3) break loop;
    s += i + ":" + j + " ";
  } while (j < 5);
}
print(s.slice(0, s.length - 1), i);
s = "";
rows: for (const row of [[1, 2], [3, -1, 4], [5]]) {
  for (const v of row) {
    if (v < 0) continue rows;
    s += v;
  }
  s += "|";
}
print(s);
s = "";
keys: for (const k in { a: 1, b: 2, c: 3 }) {
  for (const ch of "xyz") {
    if (k === "b") continue keys;
    if (k === "c" && ch === "y") break keys;
    s += k + ch + " ";
  }
}
print(s.slice(0, s.length - 1));
// A labelled block: break leaves it; code after the break does not run.
s = "";
block: {
  s += "a";
  if (s.length > 0) break block;
  s += "never";
}
s += "b";
print(s);
// Two labels on one loop: either names it.
s = "";
a: b: for (let x = 0; x < 3; x++) {
  for (let y = 0; y < 3; y++) {
    if (y === 1) continue a;
    if (x === 2) break b;
    s += x + "" + y + " ";
  }
}
print(s.slice(0, s.length - 1));
// A plain break inside a labelled block inside a loop leaves the loop.
s = "";
for (let x = 0; x < 3; x++) {
  inner: {
    if (x === 1) break;
    if (x === 0) break inner;
    s += "never";
  }
  s += "x" + x;
}
print(s);
// A label on a switch.
s = "";
sw: switch (2) {
  case 2:
    for (let x = 0; x < 3; x++) {
      if (x === 1) break sw;
      s += "in" + x;
    }
    s += "never";
}
print(s);
// Labelled continue and break through finalizers, innermost first.
let log = "";
outer2: for (let x = 0; x < 3; x++) {
  try {
    for (let y = 0; y < 3; y++) {
      try {
        if (y === 1) continue outer2;
        log += "b" + x + y;
      } finally {
        log += "(f" + x + y + ")";
      }
    }
  } finally {
    log += "[F" + x + "]";
  }
}
print(log);
log = "";
done: try {
  for (const v of [1, 2, 3]) {
    try {
      if (v === 2) break done;
      log += v;
    } finally {
      log += "<" + v + ">";
    }
  }
  log += "never";
} finally {
  log += "end";
}
print(log);
// A labelled break inside a finally that is inlined at a return: it replaces the return.
function retThrough() {
  let r = "";
  out: for (let x = 0; x < 2; x++) {
    try {
      if (x === 0) return r + "returned";
    } finally {
      r += "f" + x;
      if (x === 0) break out;
    }
  }
  return r + " broke out";
}
print(retThrough());
// A labelled loop inside a function inside a labelled loop: the labels are the function's own.
s = "";
L: for (let x = 0; x < 2; x++) {
  const f = () => {
    L: for (let y = 0; y < 3; y++) {
      if (y === 1) break L;
      s += "y" + y;
    }
    return s;
  };
  f();
  if (x === 0) continue L;
  s += "x" + x;
}
print(s);
