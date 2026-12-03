// Nested tries: the innermost handler that covers the throw takes it; a handler's own code is
// covered only by the tries around it; tries in recursion, in loops, in catch and finally
// clauses; the same binding name in nested clauses.
function level(n) {
  try {
    if (n === 0) throw "bottom";
    return level(n - 1);
  } catch (e) {
    if (n < 2) throw e + n;
    return e + n;
  }
}
print(level(2), level(4));
try {
  level(1);
} catch (e) {
  print("escaped", e);
}
let log = "";
try {
  try {
    throw 1;
  } catch (e) {
    log += "inner" + e + " ";
  }
  log += "after ";
  try {
    throw 2;
  } catch (e) {
    log += "inner" + e + " ";
    throw 3;
  }
} catch (e) {
  log += "outer" + e;
}
print(log);
// three levels, the inner two without a catch clause
log = "";
try {
  try {
    try {
      throw "x";
    } finally {
      log += "f1 ";
    }
  } finally {
    log += "f2 ";
  }
} catch (e) {
  log += "caught " + e;
}
print(log);
// a try inside a catch clause, and inside a finally clause
log = "";
try {
  throw "a";
} catch (e) {
  try {
    throw e + "b";
  } catch (e2) {
    log += e2 + " ";
  }
} finally {
  try {
    throw "c";
  } catch (e3) {
    log += e3;
  }
}
print(log);
// tries in a loop: each iteration catches its own
let caught = 0;
for (let i = 0; i < 10; i++) {
  try {
    if (i % 3 === 0) throw i;
  } catch (e) {
    caught += e;
  }
}
print(caught);
// the same binding name in nested clauses
try {
  throw "outer";
} catch (e) {
  try {
    throw "inner";
  } catch (e) {
    print(e);
  }
  print(e);
}
// a handler's code is not covered by its own try: an exception there goes to the next one out
function handlerThrows() {
  try {
    try {
      throw 1;
    } catch (e) {
      throw "from the handler " + e;
    }
  } catch (e) {
    return e;
  }
}
print(handlerThrows());
// a try around a call whose callee has tries of its own that do not catch this one
function selective(x) {
  try {
    if (x) throw "mine";
  } catch (e) {
    return "handled " + e;
  }
  throw "not mine";
}
try {
  print(selective(true));
  selective(false);
} catch (e) {
  print(e);
}
