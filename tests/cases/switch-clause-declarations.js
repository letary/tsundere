// Declarations directly in the clauses of a switch: one block for all the clauses.
function kind(x) {
  switch (typeof x) {
    case "number":
      const doubled = x * 2;
      let label = "n" + doubled;
      return label;
    case "string":
      class Tag { constructor(t) { this.t = t; } show() { return "<" + this.t + ">"; } }
      return new Tag(x).show();
    case "boolean":
      function yes() { return hoisted() + "!"; }
      return x ? yes() : "no";
    default:
      function hoisted() { return "hoisted"; }
      return hoisted();
  }
}
console.log(kind(4), kind("a"), kind(true), kind(false), kind(null));
// A binding of one clause used in a later one (fall through), and captured by a closure.
function fall(n) {
  const out = [];
  switch (n) {
    case 1:
      let shared = "from 1";
      out.push(shared);
    case 2:
      shared = (shared ?? "unset") + " then 2";
      out.push(() => shared);
      break;
    case 3: {
      let shared = "block of its own";
      out.push(shared);
    }
  }
  return out.map((v) => (typeof v === "function" ? v() : v)).join(" | ");
}
console.log(fall(1));
console.log(fall(3));
// The clause's names shadow the function's, for the whole switch and only there.
function shadow(n) {
  let v = "outer";
  switch (n) {
    case 0:
      let v = "inner";
      return v;
  }
  return v;
}
console.log(shadow(0), shadow(1));
// In a loop each run of the switch has its own bindings.
const fs = [];
for (let i = 0; i < 3; i++) {
  switch (i % 2) {
    case 0:
      const mine = i * 10;
      fs.push(() => mine);
      break;
    default:
      let other = i;
      fs.push(() => other + 100);
  }
}
console.log(fs.map((f) => f()).join());
