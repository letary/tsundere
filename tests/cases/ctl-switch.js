// switch: strict comparison, fall-through, default anywhere (also in the middle and first), break,
// case expressions evaluated in order until one matches (and not after), strings and mixed types,
// a switch with no default and no match, an empty one, nested ones, continue inside a switch going
// to the loop around it, return from a case, a var in a clause, blocks in clauses.
function classify(x) {
  let out = "";
  switch (x) {
    case 1:
      out += "one ";
    case 2:
      out += "two ";
      break;
    default:
      out += "default ";
    case "3":
      out += "three ";
      break;
    case 4: {
      const y = x * 2;
      out += "four:" + y + " ";
      break;
    }
    case null:
      out += "null ";
      break;
    case undefined:
      out += "undefined ";
  }
  return out.slice(0, out.length - 1);
}
print(classify(1), "|", classify(2), "|", classify(3), "|", classify("3"), "|", classify(4));
print(classify("1"), "|", classify(null), "|", classify(undefined), "|", classify(true), "|", classify(-0 + 4));
// Only the case expressions up to the match run; the default is taken after all of them fail.
let log = "";
function k(v) {
  log += v;
  return v;
}
function order(x) {
  log = "";
  switch (x) {
    case k("a"):
      return "A " + log;
    default:
      return "D " + log;
    case k("b"):
      return "B " + log;
    case k("c"):
      return "C " + log;
  }
}
print(order("a"), order("b"), order("c"), order("z"));
// default first, numbers that are equal as numbers only, NaN never matches, -0 matches 0.
function nums(x) {
  switch (x) {
    default:
      return "other";
    case 0:
      return "zero";
    case 1.5:
      return "one and a half";
    case 0 / 0:
      return "NaN";
  }
}
print(nums(0), nums(-0), nums(1.5), nums(3 / 2), nums(0 / 0), nums("0"), nums(false));
// No default, no match; an empty switch; a switch on an expression with effects (evaluated once).
let n = 0;
switch (n++) {
  case 5:
    print("never");
}
switch (n++) {
}
print("n", n);
// Strings, built at run time.
function color(name) {
  switch (name.toUpperCase()) {
    case "RED":
      return 1;
    case "GR" + "EEN":
      return 2;
    case `BLUE`:
      return 3;
  }
  return 0;
}
print(color("red"), color("Green"), color("blue"), color("pink"));
// continue inside a switch continues the loop around it; break leaves only the switch.
let s = "";
for (let i = 0; i < 6; i++) {
  switch (i % 3) {
    case 0:
      continue;
    case 1:
      s += "one" + i + " ";
      break;
    default:
      s += "two" + i + " ";
  }
  s += "after" + i + " ";
}
print(s.slice(0, s.length - 1));
// Nested switches, and a var in a clause (hoisted to the function).
function nested(a, b) {
  switch (a) {
    case 1:
      var r = "a1";
      switch (b) {
        case 1:
          r += "b1";
          break;
        case 2:
          r += "b2";
      }
      r += "!";
      break;
    case 2:
      r = "a2";
  }
  return r;
}
print(nested(1, 1), nested(1, 2), nested(1, 3), nested(2, 1), nested(3, 3));
// Objects compare by identity.
const o1 = { v: 1 };
const o2 = { v: 1 };
function which(x) {
  switch (x) {
    case o1:
      return "o1";
    case o2:
      return "o2";
  }
  return "neither";
}
print(which(o1), which(o2), which({ v: 1 }));
// A closure made in a clause sees the bindings of the block it is in.
const fs = [];
for (let i = 0; i < 3; i++) {
  switch (i) {
    case 1: {
      const j = i * 10;
      fs.push(() => j + i);
      break;
    }
    default:
      fs.push(() => i);
  }
}
print(fs.map((f) => f()).join());
// The discriminant is read once: a case that assigns its variable does not change it.
let d = 1;
switch (d) {
  case (d = 2):
    print("never");
    break;
  case 1:
    print("matched 1, d is", d);
}
