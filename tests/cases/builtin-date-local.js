// @env: TZ=UTC
// Local time and the texts that show it, with node's zone set to UTC (the engine's local time
// is UTC until a host supplies a zone). The zone's name, which node writes in the user's
// language, is cut off the texts that end with it.
const cut = (s) => String(s).split(" (")[0];
const d = new Date(1577934245678);
print(cut(d.toString()), d.toDateString(), cut(d.toTimeString()), cut(String(d)), cut(`${d}`), cut(d + ""));
print(d.getFullYear(), d.getMonth(), d.getDate(), d.getDay(), d.getHours(), d.getMinutes(), d.getSeconds(), d.getMilliseconds());
print(d.getTimezoneOffset(), 1 / d.getTimezoneOffset(), d.getYear());
print(new Date(2020, 0, 2, 3, 4, 5, 678).getTime(), new Date(2020, 0).getTime(), new Date(70, 0).getTime(), new Date(2020, 0, 1, 0, 0, 0, -1).toISOString());
print(Date.parse("2020-01-02T03:04:05"), Date.parse("Thu Jan 02 2020 03:04:05"), Date.parse("Thu Jan 02 2020"), Date.parse(d.toString()));
for (const t of [0, -1, -62198755200000, 253402300800000, 8.64e15, -8.64e15]) {
  const x = new Date(t);
  print(cut(x), x.toDateString(), cut(x.toTimeString()), x.getFullYear(), x.getDay());
}

// The conversions: the default hint is a string's, the number hint the time value.
const a = new Date(1000);
const b = new Date(2000);
print(a < b, a > b, a <= b, b - a, a + 1 === a.toString() + "1", a == a.toString(), a == 1000, a === a, [a].join() === a.toString());
print(cut(a[Symbol.toPrimitive]("default")), cut(a[Symbol.toPrimitive]("string")), a[Symbol.toPrimitive]("number"), typeof (a + 0));
print(cut({ [a]: 1 } ? Object.keys({ [a]: 1 })[0] : ""), cut(String([a, b])), +a, Number(b), Math.max(a, b));
const o = { valueOf: () => 5, toString: () => "five" };
print(o + "", `${o}`, o * 2);

// A date's own toString and valueOf are what its toPrimitive calls.
const c = new Date(0);
c.toString = () => "own toString";
c.valueOf = () => 123;
print(c + "", c * 1, `${c}`, String(c));
const ord = new Date(0);
ord.toString = () => ({});
print(ord + "" === "0", ord * 1);
try {
  const neither = new Date(0);
  neither.toString = () => ({});
  neither.valueOf = () => ({});
  neither + "";
} catch (e) {
  print(e.constructor.name, e.message);
}

// The local setters, exact in UTC.
const s = new Date(0);
print(s.setHours(25), s.toISOString(), s.setMonth(14), s.toISOString(), s.setFullYear(2000, 1, 30), s.toISOString());
print(s.setDate(0), s.toISOString(), s.setMinutes(-1, 61), s.toISOString(), s.setMilliseconds(1500), s.toISOString());
const shape = Date();
print(shape.length > 30, shape.indexOf("GMT") > 20, typeof shape);
