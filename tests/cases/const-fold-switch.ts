// `switch` over a module's constants (an event emitter's kinds): each `case` a compare-and-jump
// against the constant table (compile/switch.rs). Fallthrough, `default` in the middle, no match,
// case expressions with effects and ones that assign the discriminant, mixed types, NaN and -0,
// nested switches, `break` and `continue` in loops, int32's edges and past them, a discriminant
// of each kind (dynamic, `i32`, `f64`, a string).
const START = 2, CLICK = 3, MOVE = 5, END = 6, SCENE = 28, NONE = -1;
const ZERO = 0, NZ = -0, HALF = 0.5, MAX = 2147483647, MIN = -2147483648, PAST = 2147483648, BIG = 9007199254740993;
const NAME = "move";

function kind(k: any): string {
  let out = "";
  switch (k) {
    case START:
      out += "start ";
    case CLICK:
      out += "click ";
      break;
    default:
      out += "default ";
    case MOVE:
      out += "move ";
      break;
    case END: {
      out += "end ";
      break;
    }
    case SCENE:
      return "scene";
    case NONE:
  }
  return out.trim();
}
for (const k of [2, 3, 5, 6, 28, -1, 4, "2", 2.5, null, undefined, NaN, true, 5.0, -0, [5], { valueOf: () => 5 }]) {
  console.log(String(k), "->", kind(k));
}

function numbers(x: any): string {
  switch (x) {
    case ZERO:
      return "zero";
    case HALF:
      return "half";
    case MAX:
      return "max";
    case MIN:
      return "min";
    case PAST:
      return "past";
    case BIG:
      return "big";
    case NAME:
      return "name";
    default:
      return "none";
  }
}
console.log([0, -0, NZ, 0.5, 2147483647, -2147483648, 2147483648, -2147483649, 9007199254740992, "move", "0", NaN].map(numbers).join(" "));

function negZero(x: any): string {
  switch (x) {
    case NZ:
      return "nz";
    default:
      return "other";
  }
}
console.log(negZero(0), negZero(-0), negZero(false), negZero(""));

// Case expressions run in order until one matches, and no further.
let log = "";
function mark<T>(v: T, tag: string): T {
  log += tag;
  return v;
}
function ordered(x: number): string {
  log = "";
  switch (x) {
    case mark(START, "a"):
      return "A " + log;
    case CLICK:
      return "C " + log;
    case mark(MOVE, "m"):
      return "M " + log;
    default:
      return "D " + log;
    case mark(END, "e"):
      return "E " + log;
  }
}
console.log(ordered(2), "|", ordered(3), "|", ordered(5), "|", ordered(6), "|", ordered(7));

// A case expression that assigns the discriminant: the switch compares what it was.
function reassigned(x: number): string {
  let seen = "";
  switch (x) {
    case ((x = MOVE), START):
      seen = "start";
      break;
    case MOVE:
      seen = "move";
      break;
    case x:
      seen = "x";
      break;
    default:
      seen = "default";
  }
  return seen + " " + x;
}
console.log(reassigned(2), "|", reassigned(5), "|", reassigned(9));

// Nested switches, `break` and `continue` in a loop around them.
function nested(kinds: number[]): string {
  const out: string[] = [];
  outer: for (const k of kinds) {
    switch (k) {
      case START:
        for (const j of [CLICK, MOVE, END]) {
          switch (j) {
            case CLICK:
              out.push("c");
              continue;
            case MOVE:
              out.push("m");
              break;
            case END:
              out.push("e");
              continue outer;
          }
          out.push("after" + j);
        }
        break;
      case END:
        out.push("end");
        break outer;
      case SCENE:
        continue;
      default:
        out.push("?" + k);
    }
    out.push(";");
  }
  return out.join("");
}
console.log(nested([2, 28, 9, 6, 2]));

function typedI32(k: i32): string {
  switch (k) {
    case START:
      return "start";
    case MOVE:
      return "move";
    case MAX:
      return "max";
    case MIN:
      return "min";
    case HALF:
      return "half";
    case NZ:
      return "nz";
    case PAST:
      return "past";
    default:
      return "none";
  }
}
console.log([2, 5, 2147483647, -2147483648, 0, 7].map((k) => typedI32(k)).join(" "));

function typedF64(k: f64): string {
  switch (k) {
    case START:
      return "start";
    case HALF:
      return "half";
    case NZ:
      return "nz";
    case PAST:
      return "past";
    case BIG:
      return "big";
    default:
      return "none";
  }
}
console.log([2, 0.5, 0, -0, 2147483648, 9007199254740992, NaN, 3].map((k) => typedF64(k)).join(" "));

function strings(s: string): number {
  switch (s) {
    case NAME:
      return MOVE;
    case "start":
      return START;
    default:
      return NONE;
  }
}
console.log(strings("move"), strings("start"), strings("x"));
// At the module's top level, after the declarations.
switch (MOVE as number) {
  case START:
    console.log("top start");
    break;
  case MOVE:
    console.log("top move");
}
