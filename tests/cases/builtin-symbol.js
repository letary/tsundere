// Symbol: the registry (Symbol.for / keyFor), the conversions a symbol allows (String(sym),
// its methods, print) and the ones it refuses, Symbol.prototype's well-known members, and the
// names of the functions a builtin defines under a well-known symbol.
function check(f) {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}

// --- the registry
const k = Symbol.for("app.key");
print(k === Symbol.for("app.key"), k === Symbol("app.key"), Symbol.keyFor(k), k.description, String(k));
print(Symbol.keyFor(Symbol("x")), Symbol.keyFor(Symbol.iterator), Symbol.keyFor(Symbol.for("")) === "", Symbol.for("").description === "");
print(String(Symbol.for()), Symbol.keyFor(Symbol.for()), Symbol.for(12) === Symbol.for("12"), Symbol.for({ toString: () => "o" }) === Symbol.for("o"));
print(check(() => Symbol.keyFor("a")), check(() => Symbol.keyFor({})), check(() => Symbol.keyFor()), check(() => Symbol.keyFor(1)));
print(check(() => Symbol.for(Symbol("s"))), Symbol.for.length, Symbol.keyFor.length, Symbol.for.name, Symbol.keyFor.name);
// A registered symbol is a key like any other, and the same one wherever it is asked for.
const reg = { [Symbol.for("shared")]: "found" };
print(reg[Symbol.for("shared")], Symbol.for("shared") in reg, Object.keys(reg).length);

// --- conversions
const s = Symbol("desc");
const none = Symbol();
print(String(s), String(none), String(Symbol("")), s.toString(), none.description, typeof String(s));
print(s, none, Symbol.iterator, Symbol.for("in print"));
print(check(() => s + ""), check(() => `${s}`), check(() => s * 2), check(() => [s].join()), check(() => "x".concat(s)));
print(check(() => new String(s)), check(() => String(s).length), s.valueOf() === s);
print(Symbol.prototype[Symbol.toPrimitive].call(s) === s, s[Symbol.toPrimitive]("number") === s, Symbol.prototype[Symbol.toStringTag]);
print(check(() => Symbol.prototype[Symbol.toPrimitive].call(1)), check(() => Symbol.prototype.toString.call("x")));
print(check(() => Symbol.prototype.valueOf.call({})));
print(Object.prototype.toString.call(s), Object.prototype.toString.call(Symbol.prototype), s == s, s == Symbol("desc"), s === Object.getOwnPropertySymbols({ [s]: 1 })[0]);

// --- names and lengths of the functions under well-known symbols
const fp = Object.getPrototypeOf(function () {});
print(Symbol.prototype[Symbol.toPrimitive].name, Symbol.prototype[Symbol.toPrimitive].length);
print(fp[Symbol.hasInstance].name, fp[Symbol.hasInstance].length, [][Symbol.iterator].name, ""[Symbol.iterator].name);
const iterProto = Object.getPrototypeOf(Object.getPrototypeOf([].values()));
print(iterProto[Symbol.iterator].name, iterProto[Symbol.iterator].length, [].values().next.name, [].values().next.length);

// --- a symbol key with the property operations
const o = { [s]: 1, plain: 2 };
print(o.hasOwnProperty(s), Object.hasOwn(o, s), s in o, o.propertyIsEnumerable(s), o.hasOwnProperty(none), Object.hasOwn(o, none));
print(Object.prototype.hasOwnProperty.call(o, Symbol.iterator), Symbol.iterator in o, Symbol.iterator in [], Object.hasOwn([], Symbol.iterator));
print(Object.hasOwn(Array.prototype, Symbol.iterator), Array.prototype.propertyIsEnumerable(Symbol.iterator), Object.hasOwn(Symbol.prototype, Symbol.toStringTag));
print(delete o[s], o[s], Object.hasOwn(o, s), delete o[none], o.plain);
class Keyed {
  static [s]() {
    return "static";
  }
  [none]() {
    return "method";
  }
}
print(Keyed[s](), new Keyed()[none](), Object.hasOwn(Keyed, s), Object.hasOwn(Keyed.prototype, none), Keyed.prototype.propertyIsEnumerable(none));
print(check(() => (1)[s]), check(() => (s.x = 1)), check(() => (s[s] = 1)), check(() => null[s]));
