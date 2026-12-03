// Leaving a switch through a try runs the finalizer: break out of a switch from inside a try, a
// return or a throw from a case inside a try, continue / labelled break out of a switch inside a
// try (finalizers innermost first), and a finally that itself contains a switch (compiled once
// per copy of the block).
let log = "";
function f(x) {
  log = "";
  switch (x) {
    case 1:
      try {
        log += "t";
        break;
      } finally {
        log += "f";
      }
    case 2:
      log += "two";
  }
  log += ".";
  return log;
}
print(f(1), f(2));
function g(x) {
  log = "";
  try {
    switch (x) {
      case 1:
        log += "one";
        break;
      case 2:
        return "ret";
      default:
        throw "thrown";
    }
    log += " after";
  } catch (e) {
    log += "caught " + e;
  } finally {
    log += " fin";
  }
  return log;
}
print(g(1), "|", g(2), log, "|", g(3));
function loops() {
  log = "";
  outer: for (let i = 0; i < 4; i++) {
    try {
      switch (i) {
        case 0:
          continue;
        case 1:
          log += "one";
          break;
        case 2:
          try {
            break outer;
          } finally {
            log += "<inner>";
          }
      }
      log += ";";
    } finally {
      log += "[" + i + "]";
    }
  }
  return log;
}
print(loops());
function inFinally(x) {
  let r = "";
  try {
    if (x === 3) return "early";
    r += "t";
  } finally {
    switch (x) {
      case 1:
        r += "one";
        break;
      default:
        r += "def";
    }
    r += "!";
    print("finally:", r);
  }
  return r;
}
print(inFinally(1), inFinally(2), inFinally(3));
