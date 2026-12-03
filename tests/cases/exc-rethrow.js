// Rethrowing: the same value from a catch clause, a new one, after changing it, through several
// functions each of which catches and rethrows, and a catch clause that replaces the exception.
function rethrow(v) {
  try {
    throw v;
  } catch (e) {
    throw e;
  }
}
const o = { tag: "o" };
try {
  rethrow(o);
} catch (e) {
  print(e === o, e.tag);
}
try {
  try {
    throw 1;
  } catch (e) {
    throw e + 1;
  }
} catch (e) {
  print("outer", e);
}
try {
  try {
    throw { count: 1 };
  } catch (e) {
    e.count = e.count + 1;
    throw e;
  }
} catch (e) {
  print(e.count);
}
// rethrown through three frames, each one adding to a trail
const trail = [];
function a() {
  try {
    b();
  } catch (e) {
    trail.push("a");
    throw e;
  }
}
function b() {
  try {
    c();
  } catch (e) {
    trail.push("b");
    throw e;
  }
}
function c() {
  throw new RangeError("deep");
}
try {
  a();
} catch (e) {
  trail.push("top");
  print(e.name, e.message, "" + trail);
}
// a rethrown error is the same object
let first;
try {
  try {
    null.x;
  } catch (e) {
    first = e;
    throw e;
  }
} catch (e) {
  print(e === first, e instanceof TypeError);
}
// a catch clause that throws something else
try {
  try {
    throw "a";
  } catch (e) {
    throw "b";
  }
} catch (e) {
  print(e);
}
// rethrow in a loop: every iteration's exception reaches the outer handler
let total = 0;
for (let i = 0; i < 5; i++) {
  try {
    try {
      throw i;
    } catch (e) {
      throw e * 10;
    }
  } catch (e) {
    total += e;
  }
}
print(total);
