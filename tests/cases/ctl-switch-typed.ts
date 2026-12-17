// `switch` on a typed discriminant (compile/switch.rs): an `i32` against int32 cases is the
// unchecked int32 compare, an `f64` against numbers the double compare; any other case (another
// number against an `i32`, a string, `undefined`) the generic `===`. The discriminant is evaluated
// once, the cases in order until one matches; a case that assigns the discriminant's variable
// does not change what is compared.
const ONE = 1, TWO = 2, HALF = 0.5, NZ = -0, MAX = 2147483647, MIN = -2147483648, PAST = 2147483648;
const D: f64 = 3;

let calls = 0;
function next(): i32 {
  calls++;
  return i32(calls % 4);
}
function at(v: i32, log: string[]): i32 {
  log.push("c" + v);
  return v;
}
function atF(v: f64, log: string[]): f64 {
  log.push("f" + v);
  return v;
}

function ints(k: i32, j: i32, x: f64): string {
  const log: string[] = [];
  let out = "";
  switch (k) {
    case ONE:
      out = "one";
      break;
    case j:
      out = "j";
      break;
    case at(5, log):
      out = "five";
      break;
    case HALF:
      out = "half";
      break;
    case x:
      out = "x";
      break;
    case NZ:
      out = "nz";
    case MAX:
      out += "max";
      break;
    case MIN:
      out = "min";
      break;
    case PAST:
      out = "past";
      break;
    case D:
      out = "d";
      break;
    default:
      out = "default";
  }
  return out + "[" + log.join(",") + "]";
}
for (const [k, j, x] of [[1, 9, 0], [7, 7, 0], [5, 9, 0], [6, 9, 6], [0, 9, 0], [2147483647, 9, 0], [-2147483648, 9, 0], [3, 9, 0], [4, 9, 0.5]]) {
  console.log(k, j, x, ints(i32(k), i32(j), f64(x)));
}

function floats(x: f64, i: i32): string {
  const log: string[] = [];
  switch (x) {
    case TWO:
      return "two";
    case HALF:
      return "half";
    case NZ:
      return "zero";
    case i:
      return "i[" + log.join(",") + "]";
    case atF(7.25, log):
      return "seven[" + log.join(",") + "]";
    case PAST:
      return "past";
    case D:
      return "d";
    case NaN:
      return "nan";
    default:
      return "default[" + log.join(",") + "]";
  }
}
for (const [x, i] of [[2, 0], [0.5, 0], [0, 1], [-0, 1], [9, 9], [7.25, 0], [2147483648, 0], [3, 0], [NaN, 0], [1.5, 0]]) {
  console.log(x, i, floats(f64(x), i32(i)));
}

// The discriminant once, the cases in order, the first match the last evaluated.
function once(): string {
  calls = 0;
  const log: string[] = [];
  let out = "";
  for (let n: i32 = 0; n < 4; n++) {
    switch (next()) {
      case at(0, log):
        out += "a";
        break;
      case at(1, log):
        out += "b";
        continue;
      case at(2, log):
        out += "c";
      case at(3, log):
        out += "d";
    }
    out += ";";
  }
  return out + " " + calls + " " + log.join(",");
}
console.log(once());

// A case expression that assigns the discriminant's variable.
function assigns(k: i32): string {
  switch (k) {
    case ((k = 2), 1):
      return "one " + k;
    case k:
      return "k " + k;
    case 2:
      return "two " + k;
    default:
      return "default " + k;
  }
}
console.log(assigns(1), "|", assigns(2), "|", assigns(3));
function assignsF(x: f64): string {
  switch (x) {
    case ((x = 0.5), 1.5):
      return "a " + x;
    case 0.5:
      return "b " + x;
    default:
      return "c " + x;
  }
}
console.log(assignsF(1.5), "|", assignsF(0.5), "|", assignsF(2));

// Nested typed switches in a loop: `break` leaves the switch, `continue` and a label the loop.
function nested(n: i32): string {
  let out = "";
  outer: for (let i: i32 = 0; i < n; i++) {
    switch (i & 3) {
      case 0:
        switch (i32(i * 2) % 3) {
          case 0:
            out += "z";
            break;
          case TWO:
            out += "t";
            continue outer;
          default:
            out += "o";
        }
        out += "-";
        break;
      case ONE:
        continue;
      case TWO:
        if (i > 8) break outer;
        out += "2";
        break;
      default:
        out += "x";
    }
    out += ".";
  }
  return out;
}
console.log(nested(16));

// An `i32` computed: its value compared, not its text.
function computed(a: i32, b: i32): string {
  switch (i32(a + b)) {
    case MIN:
      return "wrapped";
    case 0:
      return "zero";
    default:
      return "other";
  }
}
console.log(computed(2147483647, 1), computed(5, -5), computed(1, 1));
