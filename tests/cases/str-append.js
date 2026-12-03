// `s += x` and `s = s + x` append to the string in its own cell when nothing else holds it (a
// local in a register; a module-level `let` lives in a module slot and always copies). Every
// other holder must keep seeing the old value: a copy in another variable, an array element, a
// property, a closure's variable, a parameter's argument, a constant, a key's name, the strings
// `typeof` and `Object.keys` give, an iterator over the string, a caught exception.
let top = "x";
const topCopy = top;
top += "y";
top = top + "z";
print(top, topCopy);

function copies() {
  let a = "x";
  let b = a;
  a += "y";
  print(a, b, a.length, b.length);
  let c = "p" + "q";
  const d = c;
  c += "r";
  c += "s";
  print(c, d);
}
copies();

function snapshots() {
  let s = "";
  const snaps = [];
  for (let i = 0; i < 300; i++) {
    s += String.fromCharCode(97 + (i % 26));
    if (i % 50 === 0) snaps.push(s);
  }
  print(s.length, snaps.map((t) => t.length).join(","), snaps[3].slice(-3), s.slice(0, 5), s.slice(-5));
  const held = { last: s };
  const arr = [s];
  s += "!";
  print(held.last.length, arr[0].length, s.length, held.last === arr[0], s.slice(-2));
}
snapshots();

// A string used as a key, then appended to: the new content is another key.
function keys() {
  const o = {};
  let k = "ke";
  k += "y";
  o[k] = 1;
  k += "2";
  o[k] = 2;
  k = k + "3";
  o[k] = 3;
  print(o.key, o.key2, o.key23, Object.keys(o).join(","), o[k], k);
  let r = "re";
  r += "ad";
  const before = o[r];
  r += "y";
  o.ready = 4;
  print(before, o[r], r in o, "read" in o);
}
keys();

// Constants are shared by every run of their code: each iteration starts from the literal.
function constants() {
  const outs = [];
  for (let i = 0; i < 3; i++) {
    let t = "lit";
    t += i;
    t += "-";
    outs.push(t);
  }
  print(outs.join(" "), "lit");
}
constants();
constants();

// The strings the VM keeps for `typeof` and for a key's name.
function vmStrings() {
  let ty = typeof 1;
  ty += "!";
  print(ty, typeof 2, typeof 2 === "number");
  const named = { first: 1, second: 2 };
  let firstKey = Object.keys(named)[0];
  firstKey += "X";
  print(firstKey, Object.keys(named).join(","), named.first);
  for (let kk in named) {
    kk += "?";
    print(kk);
  }
  print(Object.keys(named).join(","), JSON.stringify(named));
}
vmStrings();

// Captured variables (in cells) and closures that append.
function captured() {
  let shared = "";
  const add = (x) => {
    shared += x;
    return shared;
  };
  const seen = [];
  for (let i = 0; i < 5; i++) seen.push(add(i));
  print(shared, seen.join(","));
  let acc = "";
  const fns = [];
  for (let i = 0; i < 4; i++) {
    acc += i;
    fns.push(() => acc);
  }
  print(fns.map((f) => f()).join("|"));
}
captured();
function makeBuilder() {
  let text = "";
  return {
    push(x) {
      text += x;
      return this;
    },
    get() {
      return text;
    },
  };
}
const builder = makeBuilder();
const before = builder.push("ab").push("cd").get();
builder.push("ef");
print(before, builder.get());

// A parameter appended to inside the callee; the caller's string stays.
function shout(p) {
  p += "!";
  p = p + "!";
  return p;
}
function callers() {
  const quiet = "hey";
  let mine = "he";
  mine += "y";
  const loud = shout(mine);
  print(shout(quiet), quiet, shout(shout(quiet)), loud, mine);
}
callers();

// Doubling, chains of `+`, numbers, objects, wide and narrow pieces.
function pieces() {
  let twice = "ab";
  for (let i = 0; i < 5; i++) twice += twice;
  print(twice.length, twice.slice(0, 6));
  let chain = "<";
  chain = chain + "a" + "b";
  chain = chain + 1 + 2;
  chain += 3 + 4;
  print(chain);
  let num = "n";
  num += 1.5;
  num += -0;
  num += 12345678901234;
  num += null;
  num += undefined;
  num += true;
  num += [1, 2];
  num += { toString: () => "T" };
  print(num);
  let wide = "Ā";
  wide += "abc";
  wide += "é";
  wide += "€";
  let narrow = "abc";
  narrow += "ā";
  narrow += "d";
  print(wide.length, wide.charCodeAt(0), wide.charCodeAt(4), wide.charCodeAt(5), narrow.length, narrow.charCodeAt(3), narrow === "abcād");
  let empty = "";
  empty += "";
  empty += "a";
  empty += "";
  print(JSON.stringify(empty), empty.length);
}
pieces();

// A conversion that throws leaves the string as it was.
function throwing() {
  let safe = "keep";
  safe += "+";
  try {
    safe += {
      toString() {
        throw new Error("no");
      },
    };
  } catch (e) {
    print("caught", e.message);
  }
  print(safe);
  try {
    throw safe;
  } catch (e) {
    let thrown = e;
    thrown += "?";
    print(thrown, e, safe);
  }
}
throwing();

// Iterating the string while appending to it: the iterator holds the original.
function iterating() {
  let it = "abc";
  for (const ch of it) it += ch.toUpperCase();
  print(it);
}
iterating();

// Growth past the small cells and into a large block, read back by index.
function growth() {
  let big = "";
  for (let i = 0; i < 5000; i++) big += i % 10;
  let digits = 0;
  for (let i = 0; i < big.length; i += 13) digits += +big[i];
  print(big.length, digits, big.slice(4990), big[0], big[4999]);
  let bigWide = "Ā";
  for (let i = 0; i < 2000; i++) bigWide += "ab";
  print(bigWide.length, bigWide.charCodeAt(0), bigWide.charCodeAt(1), bigWide.charCodeAt(4000));
  const copies = [];
  let grow = "";
  for (let i = 0; i < 40; i++) {
    grow += "0123456789";
    copies.push(grow);
  }
  print(copies.every((t, i) => t.length === 10 * (i + 1)), copies[39] === grow, copies[10].length);
}
growth();

// Template literals appended, and a template that starts with the string itself.
function templates() {
  let tpl = "";
  for (let i = 0; i < 4; i++) tpl += `<${i}>`;
  const tplBefore = tpl;
  tpl = `${tpl}[end]`;
  print(tpl, tplBefore);
}
templates();
