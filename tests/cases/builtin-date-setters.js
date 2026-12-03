// The Date setters: what they return, overflow into the next field, the optional arguments,
// NaN in and out, an invalid date (setFullYear starts it from 0), the order arguments are
// converted in, and local setters checked against the local getters (true in any zone).
const base = Date.UTC(2020, 0, 31, 10, 20, 30, 400);
const d = new Date(base);
const iso = () => d.toISOString();
print(d.setUTCMilliseconds(999), iso(), d.setUTCMilliseconds(1000), iso());
print(d.setUTCSeconds(59), iso(), d.setUTCSeconds(10, 5), iso(), d.setUTCSeconds(-1), iso());
print(d.setUTCMinutes(0), iso(), d.setUTCMinutes(61, 2, 3), iso());
print(d.setUTCHours(23), iso(), d.setUTCHours(24, 0, 0, 0), iso(), d.setUTCHours(-1, 59), iso());
print(d.setUTCDate(31), iso(), d.setUTCDate(0), iso(), d.setUTCDate(32), iso());
print(d.setUTCMonth(1), iso(), d.setUTCMonth(13, 5), iso(), d.setUTCMonth(-1), iso());
print(d.setUTCFullYear(2024), iso(), d.setUTCFullYear(2023, 1, 29), iso(), d.setUTCFullYear(5, 0, 1), iso(), d.getUTCFullYear());
print(d.setTime(base), iso(), d.setTime("86400000"), iso(), d.setTime(1.9), d.getTime(), d.setTime(), d.getTime());

// NaN arguments make an invalid date; an invalid date stays invalid, but for setFullYear.
d.setTime(base);
print(d.setUTCHours(NaN), d.getTime(), d.setUTCMinutes(5), d.setUTCDate(1), d.setUTCMonth(1), d.getUTCFullYear());
print(d.setUTCFullYear(2021), iso(), new Date(NaN).setUTCFullYear(2021, 5), new Date(NaN).setFullYear(NaN));
d.setTime(base);
print(d.setUTCSeconds(1, undefined), d.getTime(), new Date(base).setUTCSeconds(), new Date(base).setUTCMilliseconds(Infinity));
print(new Date(8.64e15).setUTCMilliseconds(1), new Date(8.64e15).setUTCMilliseconds(0), new Date(0).setUTCFullYear(275760, 8, 14));

// Arguments are converted in order, all of them before an invalid date is noticed. (The time
// value is read before them, as the spec has it; V8 reads it after them, so a conversion that
// changes the date is left out here: builtin-date-setter-order.)
const log = [];
const arg = (v, name) => ({
  valueOf() {
    log.push(name);
    return v;
  },
});
const e = new Date(base);
e.setUTCHours(arg(1, "h"), arg(2, "m"), arg(3, "s"), arg(4, "ms"));
print(log.join(), e.toISOString());
log.length = 0;
const inv = new Date(NaN);
print(inv.setUTCMinutes(arg(1, "m"), arg(2, "s")), log.join());
log.length = 0;
try {
  new Date(base).setUTCMonth(arg(0, "m"), {
    valueOf() {
      throw new Error("date argument threw");
    },
  });
} catch (err) {
  print(err.message, log.join());
}

// Local setters, read back with the local getters.
const g = new Date(2020, 5, 15, 10, 20, 30, 400);
print(g.getFullYear(), g.getMonth(), g.getDate(), g.getHours(), g.getMinutes(), g.getSeconds(), g.getMilliseconds(), g.getDay());
g.setHours(5, 6, 7, 8);
print(g.getHours(), g.getMinutes(), g.getSeconds(), g.getMilliseconds(), g.getDate());
g.setMinutes(70);
print(g.getHours(), g.getMinutes());
g.setSeconds(3, 4);
g.setMilliseconds(5);
print(g.getSeconds(), g.getMilliseconds());
g.setDate(31);
print(g.getMonth(), g.getDate());
g.setMonth(0, 31);
g.setFullYear(2021);
print(g.getFullYear(), g.getMonth(), g.getDate(), g.getDay());
g.setFullYear(2022, 11, 25);
print(g.getFullYear(), g.getMonth(), g.getDate(), g.getHours(), g.getMinutes());
print(new Date(99, 0).getFullYear(), new Date(100, 0).getFullYear(), new Date(-1, 0).getFullYear(), new Date(2020, 0, 1, 25).getDate());
print(new Date(2020, 0).getTime() === new Date(2020, 0, 1, 0, 0, 0, 0).getTime(), new Date(2020, 1, 30).getMonth(), new Date(NaN, 0).getTime());
const h = new Date(2000, 0, 1);
h.setYear(99);
print(h.getFullYear(), h.getYear(), h.setYear(NaN), new Date(NaN).setYear(2001) === new Date(2001, 0, 1).getTime());

// The offset relates the local getters to the UTC ones, in any zone.
for (const t of [0, base, 1e12, -1e12]) {
  const x = new Date(t);
  const asUtc = Date.UTC(x.getFullYear(), x.getMonth(), x.getDate(), x.getHours(), x.getMinutes(), x.getSeconds(), x.getMilliseconds());
  print((asUtc - t) / 60000 === -x.getTimezoneOffset(), Number.isInteger(x.getTimezoneOffset()));
}
