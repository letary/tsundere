// Date.parse and new Date(string): the ISO forms (with a zone, and date-only forms, which are
// UTC), the texts toString and toUTCString write, the round trips, and strings that name no date.
// A date and time without a zone is local time: those are checked against the local constructor,
// which holds in any zone.
const P = (s) => print(JSON.stringify(s), Date.parse(s));
for (const s of [
  "2020",
  "2020-01",
  "2020-01-02",
  "+002020-01-02",
  "-000001-01-01",
  "+275760-09-13",
  "-271821-04-20",
  "2020-01-02T03:04Z",
  "2020-01-02T03:04:05Z",
  "2020-01-02T03:04:05.6Z",
  "2020-01-02T03:04:05.67Z",
  "2020-01-02T03:04:05.678Z",
  "2020-01-02T03:04:05.6789Z",
  "2020-01-02T03:04:05.678+05:30",
  "2020-01-02T03:04:05-08:00",
  "2020-01-02T03:04:05+0530",
  "2020-01-02t03:04:05z",
  "2020-01-02 03:04:05Z",
  "2020-01-02T24:00:00Z",
  "2020-01-02T24:00:00.000Z",
  "2020-02-30",
  "2020-02-31",
  "Thu, 01 Jan 1970 00:00:00 GMT",
  "Thu, 02 Jan 2020 03:04:05 GMT",
  "Thu Jan 02 2020 03:04:05 GMT+0000",
  "Thu Jan 02 2020 03:04:05 GMT+0530",
  "Thu Jan 02 2020 03:04:05 GMT-0800 (Pacific Standard Time)",
  "Thu Jan 02 2020 03:04:05 GMT+0000 (anything here)",
  "Wed Jan 02 2020 03:04:05 GMT+0000",
  "Thu Jan 2 2020 03:04:05 GMT+0000",
  "Thu Jan 02 2020 03:04 GMT+0000",
  "Thu Jan 02 2020 03:04:05 GMT",
  "Sat Sep 13 275760 00:00:00 GMT+0000",
]) {
  P(s);
}

// Strings that name no date.
for (const s of [
  "",
  "hello",
  "+275760-09-14",
  "2020-13-01",
  "2020-00-01",
  "2020-01-00",
  "2020-01-32",
  "2020-01-02T24:00:01Z",
  "2020-01-02T25:00:00Z",
  "2020-01-02T03:60Z",
  "2020-01-02T03:04:60Z",
  "2020-01-02T03:04:05.Z",
  "2020-01-02T3:04Z",
  "2020-01-02T03:04:05.678Z ",
  "20200102",
  "2020-01-02T",
  "2020-01-02T03:04:05+05:3",
  "Thu Jan 02 2020 03:04:05 XYZ+0000",
  "Thu Foo 02 2020",
]) {
  P(s);
}

// Local time: a date and time without a zone, the toString form without an offset.
const local = new Date(2020, 0, 2, 3, 4, 5).getTime();
print(Date.parse("2020-01-02T03:04:05") === local, Date.parse("2020-01-02T03:04:05.000") === local, Date.parse("2020-01-02 03:04:05") === local);
print(Date.parse("2020-01-02T03:04") === new Date(2020, 0, 2, 3, 4).getTime(), Date.parse("Thu Jan 02 2020 03:04:05") === local);
print(Date.parse("Thu Jan 02 2020") === new Date(2020, 0, 2).getTime(), Date.parse("2020-01-02") === Date.UTC(2020, 0, 2));

// Round trips through every text a date writes (toString and toDateString drop the
// milliseconds and the time).
for (const t of [0, 1577934245678, -1, 951782400000, -62198755200000 + 1000, 8.64e15, 1e12 + 777]) {
  const d = new Date(t);
  const ms = t - Math.floor(t / 1000) * 1000;
  print(
    Date.parse(d.toISOString()) === t,
    Date.parse(d.toUTCString()) === t - ms,
    new Date(d.toISOString()).getTime() === t,
    Date.parse(JSON.parse(JSON.stringify(d))) === t,
  );
}
for (const t of [0, 1577934245678, 951782400000, 8.64e15 - 86400000]) {
  const d = new Date(t);
  const ms = t - Math.floor(t / 1000) * 1000;
  print(Date.parse(d.toString()) === t - ms, Date.parse(d.toDateString()) === new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime());
}

// The argument is converted to a string.
print(Date.parse({ toString: () => "2020-01-02" }), Date.parse(2020), Date.parse(), Date.parse(null));
print(new Date("2020-01-02T03:04:05.678Z").getTime(), new Date("nope").getTime(), new Date("1970").getTime());
