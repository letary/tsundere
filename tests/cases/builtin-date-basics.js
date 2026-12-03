// Date: the constructor's forms, the time value, the UTC getters, the texts that do not depend
// on the time zone (toISOString, toUTCString, toJSON), Date.UTC, invalid dates, conversions to
// numbers, and the receiver checks. Nothing here prints local time.
const d = new Date(1577934245678); // 2020-01-02T03:04:05.678Z
print(d.getTime(), d.valueOf(), +d, d - 0, Number(d), d * 1);
print(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate(), d.getUTCDay(), d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds(), d.getUTCMilliseconds());
print(d.toISOString(), d.toUTCString(), d.toGMTString(), d.toJSON(), JSON.stringify(d), JSON.stringify({ when: d, list: [d] }));

// The forms of the constructor.
print(new Date(0).toISOString(), new Date(-1).toISOString(), new Date(1.9).getTime(), new Date(-1.9).getTime(), 1 / new Date(-0).getTime());
print(new Date(d).getTime(), new Date(new Date(5)).getTime(), new Date("2020-01-02T03:04:05.678Z").getTime());
print(new Date({ valueOf: () => 42 }).getTime(), new Date({ toString: () => "1970-01-01T00:00:01Z", valueOf: undefined }).getTime());
print(new Date(true).getTime(), new Date(null).getTime(), new Date(undefined).getTime(), new Date("").getTime(), new Date([]).getTime());
print(new Date(8.64e15).toISOString(), new Date(-8.64e15).toISOString(), new Date(8.64e15 + 1).getTime(), new Date(Infinity).getTime());
const before = Date.now();
const fresh = new Date();
const after = Date.now();
print(typeof before, Number.isInteger(before), before <= fresh.getTime() && fresh.getTime() <= after, before > 1.7e12);
print(typeof Date(), typeof Date(0), Date(0) === Date(1, 2, 3) || Date(0).length > 20);

// Date.UTC.
print(Date.UTC(2020, 0, 2, 3, 4, 5, 678), Date.UTC(2020), Date.UTC(2020, 1), Date.UTC(99, 0), Date.UTC(100, 0), Date.UTC(-1, 0));
print(Date.UTC(), Date.UTC(NaN), Date.UTC(2020, NaN), Date.UTC(2020, 0, 1, Infinity), Date.UTC(1e6, 0), Date.UTC(275760, 8, 13), Date.UTC(275760, 8, 13, 0, 0, 0, 1));
print(Date.UTC(2020, 12, 1), Date.UTC(2020, -1, 1), Date.UTC(2020, 0, 0), Date.UTC(2020, 0, 32), Date.UTC(2020, 1, 29, 24), Date.UTC(2020, 0, 1.9, 1.9));
print(Date.UTC(2020, 0, 1, 0, 0, 0, -1), Date.UTC(1970, 0, 1, 0, 0, 0, 0.5), Date.UTC(1969, 11, 31, 23, 59, 59, 999), Date.UTC(-271821, 3, 20));

// Years at the edges of the text forms.
for (const t of [Date.UTC(0, 0, 1) - Date.UTC(1900, 0, 1) + Date.UTC(0, 0, 1), -62198755200000, -62167219200000, 253402300799999, 253402300800000, 8.64e15, -8.64e15]) {
  const x = new Date(t);
  print(x.toISOString(), x.toUTCString(), x.getUTCFullYear(), x.getUTCDay());
}
const y0 = new Date(Date.UTC(2000, 0, 1));
y0.setUTCFullYear(0);
print(y0.toISOString(), y0.getUTCFullYear());

// Invalid dates.
const bad = new Date(NaN);
print(bad.getTime(), bad.getUTCFullYear(), bad.getUTCDay(), bad.getDate(), bad.getTimezoneOffset(), bad.valueOf(), +bad);
print(String(bad), bad.toString(), bad.toUTCString(), bad.toDateString(), bad.toTimeString(), bad.toJSON(), JSON.stringify([bad]));
try {
  bad.toISOString();
} catch (e) {
  print(e.constructor.name, e.message);
}
print(new Date("not a date").getTime(), new Date({}).getTime(), isNaN(new Date(Symbol.iterator.description)));

// toJSON is generic.
print(Date.prototype.toJSON.call({ toISOString: () => "custom" }), Date.prototype.toJSON.call({ valueOf: () => -Infinity, toISOString: () => "x" }));
try {
  Date.prototype.toJSON.call({ toISOString: 5 });
} catch (e) {
  print(e.message);
}

// Subclasses.
class Day extends Date {
  constructor(t) {
    super(t);
    this.label = "day";
  }
  iso() {
    return this.toISOString().slice(0, 10);
  }
}
const day = new Day(86400000);
print(day.iso(), day.label, day instanceof Date, day.getTime(), Object.prototype.toString.call(day), JSON.stringify(day));

// The constructor and its prototype.
print(Date.name, Date.length, Date.UTC.length, Date.parse.length, Date.now.length, Date.prototype.constructor === Date);
print(Date.prototype.setHours.length, Date.prototype.setFullYear.length, Date.prototype.toJSON.length, Date.prototype.toGMTString === Date.prototype.toUTCString);
print(Date.prototype[Symbol.toPrimitive].name, Date.prototype[Symbol.toPrimitive].length, Object.prototype.toString.call(d), Object.keys(d).length);

// Receivers that are not dates.
const attempt = (f) => {
  try {
    print("ok", f());
  } catch (e) {
    print(e.constructor.name + ":", e.message);
  }
};
attempt(() => Date.prototype.getTime.call({}));
attempt(() => Date.prototype.valueOf.call(5));
attempt(() => Date.prototype.getUTCDay.call(new Map()));
attempt(() => Date.prototype.setTime.call({}, 0));
attempt(() => Date.prototype.toISOString.call(new Map()));
attempt(() => Date.prototype.toUTCString.call("2020"));
attempt(() => Date.prototype[Symbol.toPrimitive].call(5, "number"));
attempt(() => d[Symbol.toPrimitive]("bad"));
attempt(() => d[Symbol.toPrimitive]());
attempt(() => d[Symbol.toPrimitive]("number"));
attempt(() => new Date(Symbol()));
