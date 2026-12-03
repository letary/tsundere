// @engine: the spec reads a date's time value before converting a setter's arguments; V8 (node)
// reads it after them, so a conversion that changes the date gives another result there.
const base = Date.UTC(2020, 5, 15, 10, 20, 30, 400);
const f = new Date(base);
print(f.setUTCDate({ valueOf() { f.setTime(0); return 1; } }), f.toISOString());
const g = new Date(base);
print(g.setUTCHours({ valueOf() { g.setTime(NaN); return 1; } }), g.toISOString());
const h = new Date(NaN);
print(h.setUTCMinutes({ valueOf() { h.setTime(0); return 1; } }), h.getTime());
const y = new Date(NaN);
print(y.setUTCFullYear({ valueOf() { y.setTime(base); return 2000; } }), y.toISOString());
