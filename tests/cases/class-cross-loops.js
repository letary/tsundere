// Class bodies inside loops and loops inside class bodies: a per-iteration binding captured by a
// method, a field initialiser or a static block; a loop counter a class body writes; for..of and
// for..in in a constructor; switch in a method.
const classes = [];
for (let i = 0; i < 3; i++) {
  classes.push(
    class {
      v = i * 10;
      static s = i;
      get() {
        return i;
      }
    },
  );
}
print(classes.map((C) => `${C.s}:${new C().v}:${new C().get()}`).join());

function skips(n) {
  let out = 0;
  for (let i = 0; i < n; i++) {
    class Jump {
      constructor() {
        i += 2;
      }
    }
    class Field {
      x = (i = i + 1);
    }
    if (i === 1) new Jump();
    if (i === 6) new Field();
    out++;
  }
  return out;
}
print(skips(10));

class Tally {
  constructor(items, extra) {
    this.total = 0;
    for (const it of items) this.total += it;
    for (const k in extra) this.total += extra[k];
    let j = 0;
    while (j < 3) {
      j++;
      if (j === 2) continue;
      this.total += 100;
    }
  }
  classify(list) {
    const out = [];
    for (let i = 0; i < list.length; i++) {
      switch (typeof list[i]) {
        case "number":
          out.push(list[i] > this.total ? "big" : "small");
          break;
        case "string":
          out.push("text");
          break;
        default:
          out.push("other");
      }
    }
    return out.join();
  }
  each(fn) {
    for (const [k, v] of Object.entries(this)) fn(k, v);
  }
}
const t = new Tally([1, 2, 3], { a: 4, b: 5 });
print(t.total, t.classify([1, 1000, "x", null]));
t.each((k, v) => print(k, v));

// A counter that a method of a class made in the loop reads after the loop moved on.
const getters = [];
for (let k = 0; k < 3; k++) {
  const o = new (class {
    read() {
      return k;
    }
  })();
  getters.push(o);
}
print(getters.map((g) => g.read()).join());
