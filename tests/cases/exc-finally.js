// finally runs on every way out of the try: falling through, after a catch clause, on an
// exception no clause catches (which then goes on), in order from the inside out; it sees the
// variables as the try left them.
let log = "";
function run(f) {
  log = "";
  try {
    f();
  } catch (e) {
    log += "!" + e;
  }
  return log;
}
print(
  run(() => {
    try {
      log += "b";
    } finally {
      log += "f";
    }
    log += "a";
  }),
);
print(
  run(() => {
    try {
      log += "b";
      throw 1;
    } catch (e) {
      log += "c" + e;
    } finally {
      log += "f";
    }
    log += "a";
  }),
);
print(
  run(() => {
    try {
      log += "b";
      throw 2;
    } finally {
      log += "f";
    }
  }),
);
print(
  run(() => {
    try {
      log += "b";
    } catch (e) {
      log += "c";
    } finally {
      log += "f";
    }
  }),
);
print(
  run(() => {
    try {
      throw 3;
    } catch (e) {
      log += "c";
      throw e + 1;
    } finally {
      log += "f";
    }
  }),
);
// nested finalizers run innermost first
print(
  run(() => {
    try {
      try {
        try {
          throw "x";
        } finally {
          log += "1";
        }
      } finally {
        log += "2";
      }
    } finally {
      log += "3";
    }
  }),
);
// finally sees the variables as the try left them
let v = 0;
try {
  v = 1;
  try {
    v = 2;
    throw 0;
  } finally {
    v = v * 10;
  }
} catch (e) {
  v = v + 1;
}
print(v);
// empty blocks
try {
} finally {
  print("empty try");
}
try {
  print("empty finally");
} finally {
}
// declarations inside a finally clause, which is compiled more than once
function decl(x) {
  try {
    if (x) return "early";
  } finally {
    const local = x ? 1 : 2;
    function helper() {
      return local * 10;
    }
    log += helper();
  }
  return "late";
}
log = "";
print(decl(true), decl(false), log);
