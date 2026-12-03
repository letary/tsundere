// return, break and continue that leave a try run its finally first, innermost first through
// several; a return's value is computed before the finalizers run; a return, break or continue
// inside a finally replaces what was leaving; an exception inside a finally replaces the one in
// flight and is caught by the tries around it, not by its own.
let log = "";
function ret1() {
  try {
    log += "t";
    return "r";
  } finally {
    log += "f";
  }
}
log = "";
print(ret1(), log);
function retValue() {
  let x = 1;
  try {
    return x;
  } finally {
    x = 2;
    log += x;
  }
}
log = "";
print(retValue(), log);
function retDeep() {
  try {
    try {
      try {
        return "deep";
      } finally {
        log += "1";
      }
    } catch (e) {
      log += "never";
    } finally {
      log += "2";
    }
  } finally {
    log += "3";
  }
}
log = "";
print(retDeep(), log);
function retCatch() {
  try {
    throw 1;
  } catch (e) {
    return "c" + e;
  } finally {
    log += "f";
  }
}
log = "";
print(retCatch(), log);
function override() {
  try {
    return "try";
  } finally {
    return "finally";
  }
}
function swallow() {
  try {
    throw new Error("lost");
  } finally {
    return "kept";
  }
}
function swallowCatch() {
  try {
    throw 1;
  } catch (e) {
    throw 2;
  } finally {
    return "kept too";
  }
}
print(override(), swallow(), swallowCatch());
// break and continue across one finalizer
log = "";
for (let i = 0; i < 5; i++) {
  try {
    if (i === 1) continue;
    if (i === 3) break;
    log += "b" + i;
  } finally {
    log += "f" + i;
  }
}
print(log);
// across two finalizers, from a catch clause
log = "";
let k = 0;
while (k < 10) {
  k++;
  try {
    try {
      if (k === 2) throw "skip";
      if (k === 4) break;
      log += k;
    } catch (e) {
      log += "c";
      continue;
    } finally {
      log += "i";
    }
  } finally {
    log += "o";
  }
  log += ".";
}
print(log, k);
// a break that stays inside the try: only the inner finally runs per iteration
log = "";
try {
  for (let i = 0; i < 3; i++) {
    try {
      if (i === 1) break;
    } finally {
      log += "in" + i;
    }
  }
  log += " after";
} finally {
  log += " out";
}
print(log);
// a return through the finalizers of tries around loops
function search(rows) {
  try {
    for (let i = 0; i < rows.length; i++) {
      try {
        for (let j = 0; j < rows[i].length; j++) {
          if (rows[i][j] === 0) return i * 10 + j;
        }
      } finally {
        log += "r" + i;
      }
    }
  } finally {
    log += "!";
  }
  return -1;
}
log = "";
print(search([[1, 2], [3, 0, 5]]), log);
log = "";
print(search([[1]]), log);
// an exception inside finally replaces the exception and the return in flight
function replaceThrow() {
  try {
    throw "first";
  } finally {
    throw "second";
  }
}
function replaceReturn() {
  try {
    return "value";
  } finally {
    throw "thrown";
  }
}
try {
  replaceThrow();
} catch (e) {
  print(e);
}
try {
  replaceReturn();
} catch (e) {
  print(e);
}
// the exception from a finally that a return runs goes to the try around it
function inner() {
  try {
    try {
      return 1;
    } finally {
      throw "from finally";
    }
  } catch (e) {
    return "caught " + e;
  }
}
print(inner());
// ... and not to the catch clause of the finally's own try
function ownCatch() {
  try {
    try {
      return 1;
    } catch (e) {
      return "own catch";
    } finally {
      throw "f";
    }
  } catch (e) {
    return "outer " + e;
  }
}
print(ownCatch());
// a finally that runs for a return in a catch clause and throws: the outer try takes it
function catchReturnThrow() {
  try {
    try {
      throw 1;
    } catch (e) {
      return "never";
    } finally {
      throw "from finally";
    }
  } catch (e) {
    return "outer " + e;
  }
}
print(catchReturnThrow());
// break inside a finally ends the loop and drops the exception
log = "";
for (let i = 0; i < 3; i++) {
  try {
    throw i;
  } finally {
    log += i;
    break;
  }
}
print(log);
// continue inside a finally drops the exception and goes on
let count = 0;
for (let i = 0; i < 4; i++) {
  try {
    if (i % 2 === 0) throw "x";
    count += 10;
  } finally {
    count++;
    continue;
  }
}
print(count);
// a return in a finally that a return runs: the inner value is lost
function twoReturns() {
  try {
    try {
      return "inner";
    } finally {
      log += "a";
    }
  } finally {
    log += "b";
    return "outer";
  }
}
log = "";
print(twoReturns(), log);
// a returned value that a finalizer replaces through a closure: the return keeps the old one
function viaClosure() {
  let x = { v: 1 };
  const bump = () => {
    x = { v: x.v + 1 };
  };
  try {
    return x;
  } finally {
    bump();
    log += x.v;
  }
}
log = "";
print(viaClosure().v, log);
// a break out of a loop in a finally clause, and a finally of a try in a loop in a finally
function nestedInFinally() {
  let out = "";
  try {
    out += "t";
  } finally {
    for (let i = 0; i < 3; i++) {
      try {
        if (i === 2) break;
        out += i;
      } finally {
        out += "f";
      }
    }
  }
  return out;
}
print(nestedInFinally());
