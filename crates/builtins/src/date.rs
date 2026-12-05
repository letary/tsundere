//! `Date`: the constructor, its statics (`now`, `parse`, `UTC`) and `Date.prototype`.
//!
//! A date is an object with native data: its time value (`DateValue`), milliseconds since the
//! epoch or NaN for an invalid date. The arithmetic, the time zone and the texts are
//! `date_time.rs`, the parser `date_parse.rs`. Local time is UTC until a host supplies a zone
//! (`date_time::zone_offset`), so the local getters and setters give what the UTC ones do, through
//! the one conversion that would apply a zone.
//!
//! `Date.prototype[Symbol.toPrimitive]` makes the default hint a string's (`date + ""` is its
//! text, `date - 0` its time value). ToPrimitive looks for that method once the program has
//! made a date (`Cx::new_instance_with` notes it, `Runtime::hooks`), so a program that makes
//! none converts objects as fast as before.
//!
//! `toLocaleString`, `toLocaleDateString` and `toLocaleTimeString` give the text of `toString`,
//! `toDateString` and `toTimeString`: there is no locale data (no `Intl`).

use crate::date_parse::parse;
use crate::date_time::{
    Fields, date_string, fields, iso_string, local_time, make_date, make_day, make_full_year, make_time, time_clip, time_string,
    to_date_string, utc, utc_string,
};
use crate::message_text;
use crate::string::units;
use tsundere_core::native::{Args, Class, Cx, Handle, Hint, Table, Throw};
use std::time::{SystemTime, UNIX_EPOCH};

pub static DATE: Class = Class {
    name: "Date",
    constructor: date,
    length: 7,
    prototype: &PROTOTYPE,
    statics: &STATICS,
    extends: None,
    intrinsic: None,
};

const STATICS: Table = Table { methods: &[("now", now, 0), ("parse", parse_static, 1), ("UTC", utc_static, 7)], ..Table::EMPTY };

const PROTOTYPE: Table = Table {
    methods: &[
        ("getDate", get_date, 0),
        ("getDay", get_day, 0),
        ("getFullYear", get_full_year, 0),
        ("getHours", get_hours, 0),
        ("getMilliseconds", get_milliseconds, 0),
        ("getMinutes", get_minutes, 0),
        ("getMonth", get_month, 0),
        ("getSeconds", get_seconds, 0),
        ("getTime", get_time, 0),
        ("getTimezoneOffset", get_timezone_offset, 0),
        ("getUTCDate", get_utc_date, 0),
        ("getUTCDay", get_utc_day, 0),
        ("getUTCFullYear", get_utc_full_year, 0),
        ("getUTCHours", get_utc_hours, 0),
        ("getUTCMilliseconds", get_utc_milliseconds, 0),
        ("getUTCMinutes", get_utc_minutes, 0),
        ("getUTCMonth", get_utc_month, 0),
        ("getUTCSeconds", get_utc_seconds, 0),
        ("getYear", get_year, 0),
        ("setDate", set_date, 1),
        ("setFullYear", set_full_year, 3),
        ("setHours", set_hours, 4),
        ("setMilliseconds", set_milliseconds, 1),
        ("setMinutes", set_minutes, 3),
        ("setMonth", set_month, 2),
        ("setSeconds", set_seconds, 2),
        ("setTime", set_time, 1),
        ("setUTCDate", set_utc_date, 1),
        ("setUTCFullYear", set_utc_full_year, 3),
        ("setUTCHours", set_utc_hours, 4),
        ("setUTCMilliseconds", set_utc_milliseconds, 1),
        ("setUTCMinutes", set_utc_minutes, 3),
        ("setUTCMonth", set_utc_month, 2),
        ("setUTCSeconds", set_utc_seconds, 2),
        ("setYear", set_year, 1),
        ("toDateString", to_date_string_method, 0),
        ("toISOString", to_iso_string, 0),
        ("toJSON", to_json, 1),
        ("toLocaleDateString", to_locale_date_string, 0),
        ("toLocaleString", to_locale_string, 0),
        ("toLocaleTimeString", to_locale_time_string, 0),
        ("toString", to_string, 0),
        ("toTimeString", to_time_string, 0),
        ("toUTCString", to_utc_string, 0),
        ("valueOf", value_of, 0),
        ("@@toPrimitive", to_primitive, 1),
    ],
    aliases: &[("toGMTString", "toUTCString")],
    ..Table::EMPTY
};

/// A date's native data: its time value.
struct DateValue(f64);
impl tsundere_core::native::Trace for DateValue {}

/// Whether `v` is a date (has a time value: JS's `[[DateValue]]`).
pub(crate) fn is_date(cx: &mut Cx, v: &Handle) -> bool {
    cx.with_data(v, |_: &mut DateValue| ()).is_some()
}

/// The time value of `v`, when it is a date (NaN for an invalid one).
pub(crate) fn time_value(cx: &mut Cx, v: &Handle) -> Option<f64> {
    cx.with_data(v, |d: &mut DateValue| d.0)
}

/// The current time value: whole milliseconds since the epoch, from the system's clock.
fn now_ms() -> f64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_millis() as f64,
        Err(e) => -(e.duration().as_millis() as f64),
    }
}

/// `new Date()`, `new Date(value)`, `new Date(year, month, date?, hours?, minutes?, seconds?,
/// ms?)`; `Date()` without `new` is the current time's text, whatever its arguments.
pub fn date(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !cx.is_construct() {
        return cx.string(&to_date_string(now_ms()));
    }
    let tv = match args.len() {
        0 => now_ms(),
        1 => {
            let v = args.get(0);
            match cx.with_data(v, |d: &mut DateValue| d.0) {
                Some(t) => t,
                None => {
                    let p = cx.to_primitive(v, Hint::Default)?;
                    if p.is_string() { parse(units(&p)) } else { cx.to_number(&p)? }
                }
            }
        }
        _ => utc(date_from_parts(cx, args)?),
    };
    Ok(cx.new_instance_with(&DATE, DateValue(time_clip(tv))))
}

/// The date `(year, month, date = 1, hours = 0, minutes = 0, seconds = 0, ms = 0)` names, before
/// TimeClip (local time for the constructor, UTC for `Date.UTC`); each part is ToNumber'd in
/// order, a year 0..=99 is 1900 + it.
fn date_from_parts(cx: &mut Cx, args: Args) -> Result<f64, Throw> {
    let mut parts = [f64::NAN, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    for (i, p) in parts.iter_mut().enumerate() {
        if i == 0 || i < args.len() {
            *p = cx.to_number(args.get(i))?;
        }
    }
    let [y, m, dt, h, min, s, ms] = parts;
    Ok(make_date(make_day(make_full_year(y), m, dt), make_time(h, min, s, ms)))
}

/// `Date.now()`.
pub fn now(_cx: &mut Cx, _this: &Handle, _args: Args) -> Result<Handle, Throw> {
    Ok(Handle::number(now_ms()))
}

/// `Date.parse(string)`: the time value of ToString(string), NaN when it is no date the parser
/// takes (`date_parse.rs`).
pub fn parse_static(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = cx.to_string(args.get(0))?;
    Ok(Handle::number(parse(units(&s))))
}

/// `Date.UTC(year, month = 0, date = 1, hours, minutes, seconds, ms)`: the time value of that
/// date in UTC.
pub fn utc_static(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::number(time_clip(date_from_parts(cx, args)?)))
}

// ---------------------------------------------------------------------------------------------
// The receiver

/// thisTimeValue(this), with the message V8's getters give.
fn this_time(cx: &mut Cx, this: &Handle) -> Result<f64, Throw> {
    match cx.with_data(this, |d: &mut DateValue| d.0) {
        Some(t) => Ok(t),
        None => Err(cx.type_error("this is not a Date object.")),
    }
}

/// thisTimeValue(this), with the message V8's other methods give, naming `method`.
fn this_time_of(cx: &mut Cx, this: &Handle, method: &str) -> Result<f64, Throw> {
    match cx.with_data(this, |d: &mut DateValue| d.0) {
        Some(t) => Ok(t),
        None => Err(crate::collection::incompatible(cx, &format!("Date.prototype.{method}"), this)),
    }
}

/// Sets the time value of the date `this` (checked already) to `t`: what a setter returns.
fn store(cx: &mut Cx, this: &Handle, t: f64) -> Handle {
    cx.with_data(this, |d: &mut DateValue| d.0 = t);
    Handle::number(t)
}

// ---------------------------------------------------------------------------------------------
// Getters

/// A getter: NaN for an invalid date, else `$field` of the fields of its local (`$local`) or
/// UTC time.
macro_rules! getter {
    ($($(#[$doc:meta])* $name:ident, $local:expr, $field:ident;)*) => {$(
        $(#[$doc])*
        pub fn $name(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
            let t = this_time(cx, this)?;
            if t.is_nan() {
                return Ok(Handle::number(f64::NAN));
            }
            let f: Fields = fields(if $local { local_time(t) } else { t });
            Ok(Handle::integer(f.$field))
        }
    )*};
}

getter! {
    /// `getDate()`: the day of the month, 1..=31.
    get_date, true, date;
    /// `getDay()`: the day of the week, 0 (Sunday) ..= 6.
    get_day, true, weekday;
    get_full_year, true, year;
    get_hours, true, hours;
    get_milliseconds, true, ms;
    get_minutes, true, minutes;
    /// `getMonth()`: 0 (January) ..= 11.
    get_month, true, month;
    get_seconds, true, seconds;
    get_utc_date, false, date;
    get_utc_day, false, weekday;
    get_utc_full_year, false, year;
    get_utc_hours, false, hours;
    get_utc_milliseconds, false, ms;
    get_utc_minutes, false, minutes;
    get_utc_month, false, month;
    get_utc_seconds, false, seconds;
}

/// `getTime()`: the time value.
pub fn get_time(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    Ok(Handle::number(this_time(cx, this)?))
}

/// `valueOf()`: the time value.
pub fn value_of(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    Ok(Handle::number(this_time(cx, this)?))
}

/// `getTimezoneOffset()`: UTC minus local time, in minutes.
pub fn get_timezone_offset(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let t = this_time(cx, this)?;
    Ok(Handle::number((t - local_time(t)) / 60_000.0))
}

/// `getYear()` (Annex B): the local year minus 1900.
pub fn get_year(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let t = this_time_of(cx, this, "getYear")?;
    if t.is_nan() {
        return Ok(Handle::number(f64::NAN));
    }
    Ok(Handle::integer(fields(local_time(t)).year - 1900))
}

// ---------------------------------------------------------------------------------------------
// Setters

/// The field a setter starts at; it takes the ones after it too, as optional arguments
/// (`setHours(h, m, s, ms)`, `setFullYear(y, m, d)`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Ms,
    Seconds,
    Minutes,
    Hours,
    Date,
    Month,
    FullYear,
}

impl Field {
    /// Where the field is in (year, month, date, hours, minutes, seconds, ms).
    fn index(self) -> usize {
        match self {
            Field::FullYear => 0,
            Field::Month => 1,
            Field::Date => 2,
            Field::Hours => 3,
            Field::Minutes => 4,
            Field::Seconds => 5,
            Field::Ms => 6,
        }
    }

    /// How many arguments the setter takes.
    fn count(self) -> usize {
        match self {
            Field::Ms | Field::Date => 1,
            Field::Seconds | Field::Month => 2,
            Field::Minutes | Field::FullYear => 3,
            Field::Hours => 4,
        }
    }
}

/// A setter's steps: the time value is read, the arguments are ToNumber'd in order (the first
/// always, the others when passed), an invalid date stays invalid (but for `setFullYear`, which
/// starts from +0), the fields are replaced in local (`local`) or UTC time, and the date is put
/// back together and clipped. The time value is the one read before the conversions, as the
/// spec has it (V8 reads it after them: a conversion that changes the date is seen there).
fn set_fields(cx: &mut Cx, this: &Handle, args: Args, method: &str, local: bool, first: Field) -> Result<Handle, Throw> {
    let t = this_time_of(cx, this, method)?;
    let mut v = [None; 4];
    for (i, slot) in v.iter_mut().enumerate().take(first.count()) {
        if i == 0 || i < args.len() {
            *slot = Some(cx.to_number(args.get(i))?);
        }
    }
    let t = if t.is_nan() {
        if first != Field::FullYear {
            return Ok(Handle::number(f64::NAN));
        }
        0.0
    } else if local {
        local_time(t)
    } else {
        t
    };
    let f = fields(t);
    let mut p = [f.year, f.month, f.date, f.hours, f.minutes, f.seconds, f.ms].map(|x| x as f64);
    for (i, x) in v.into_iter().take(first.count()).enumerate() {
        if let Some(x) = x {
            p[first.index() + i] = x;
        }
    }
    let [y, mo, d, h, mi, s, ms] = p;
    let date = make_date(make_day(y, mo, d), make_time(h, mi, s, ms));
    let u = time_clip(if local { utc(date) } else { date });
    Ok(store(cx, this, u))
}

/// The setters, each `set_fields` with its field and time.
macro_rules! setter {
    ($($name:ident, $method:literal, $local:expr, $field:ident;)*) => {$(
        pub fn $name(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
            set_fields(cx, this, args, $method, $local, Field::$field)
        }
    )*};
}

setter! {
    set_milliseconds, "setMilliseconds", true, Ms;
    set_seconds, "setSeconds", true, Seconds;
    set_minutes, "setMinutes", true, Minutes;
    set_hours, "setHours", true, Hours;
    set_date, "setDate", true, Date;
    set_month, "setMonth", true, Month;
    set_full_year, "setFullYear", true, FullYear;
    set_utc_milliseconds, "setUTCMilliseconds", false, Ms;
    set_utc_seconds, "setUTCSeconds", false, Seconds;
    set_utc_minutes, "setUTCMinutes", false, Minutes;
    set_utc_hours, "setUTCHours", false, Hours;
    set_utc_date, "setUTCDate", false, Date;
    set_utc_month, "setUTCMonth", false, Month;
    set_utc_full_year, "setUTCFullYear", false, FullYear;
}

/// `setTime(time)`: TimeClip(ToNumber(time)).
pub fn set_time(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    this_time_of(cx, this, "setTime")?;
    let t = cx.to_number(args.get(0))?;
    Ok(store(cx, this, time_clip(t)))
}

/// `setYear(year)` (Annex B): the local year, a year 0..=99 being 1900 + it; an invalid date
/// starts from +0.
pub fn set_year(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let t = this_time_of(cx, this, "setYear")?;
    let y = cx.to_number(args.get(0))?;
    let t = if t.is_nan() { 0.0 } else { local_time(t) };
    if y.is_nan() {
        return Ok(store(cx, this, f64::NAN));
    }
    let f = fields(t);
    let day = make_day(make_full_year(y), f.month as f64, f.date as f64);
    let time = make_time(f.hours as f64, f.minutes as f64, f.seconds as f64, f.ms as f64);
    Ok(store(cx, this, time_clip(utc(make_date(day, time)))))
}

// ---------------------------------------------------------------------------------------------
// Text and conversions

/// `toString()`: `Thu Jan 01 1970 00:00:00 GMT+0000 (Coordinated Universal Time)`, or
/// "Invalid Date".
pub fn to_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let t = this_time_of(cx, this, "toString")?;
    cx.string(&to_date_string(t))
}

/// `toDateString()`: `Thu Jan 01 1970`, local.
pub fn to_date_string_method(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let t = this_time_of(cx, this, "toDateString")?;
    cx.string(&if t.is_nan() { "Invalid Date".to_string() } else { date_string(local_time(t)) })
}

/// `toTimeString()`: `00:00:00 GMT+0000 (Coordinated Universal Time)`, local.
pub fn to_time_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let t = this_time_of(cx, this, "toTimeString")?;
    cx.string(&if t.is_nan() { "Invalid Date".to_string() } else { time_string(t) })
}

/// `toUTCString()`, also `toGMTString()`: `Thu, 01 Jan 1970 00:00:00 GMT`.
pub fn to_utc_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let t = this_time_of(cx, this, "toUTCString")?;
    cx.string(&if t.is_nan() { "Invalid Date".to_string() } else { utc_string(t) })
}

/// `toISOString()`: `1970-01-01T00:00:00.000Z`; a RangeError for an invalid date.
pub fn to_iso_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let t = this_time_of(cx, this, "toISOString")?;
    if t.is_nan() {
        return Err(cx.range_error("Invalid time value"));
    }
    cx.string(&iso_string(t))
}

/// `toLocaleString()`: `toString`'s text (no locale data).
pub fn to_locale_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let t = this_time_of(cx, this, "toLocaleString")?;
    cx.string(&to_date_string(t))
}

/// `toLocaleDateString()`: `toDateString`'s text (no locale data).
pub fn to_locale_date_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let t = this_time_of(cx, this, "toLocaleDateString")?;
    cx.string(&if t.is_nan() { "Invalid Date".to_string() } else { date_string(local_time(t)) })
}

/// `toLocaleTimeString()`: `toTimeString`'s text (no locale data).
pub fn to_locale_time_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let t = this_time_of(cx, this, "toLocaleTimeString")?;
    cx.string(&if t.is_nan() { "Invalid Date".to_string() } else { time_string(t) })
}

/// `toJSON(key)`: null when ToPrimitive(this, number) is a number that is not finite, else
/// `this.toISOString()`. Generic: any object with a `toISOString` will do.
pub fn to_json(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let o = crate::to_object(cx, this)?;
    let tv = cx.to_primitive(o, Hint::Number)?;
    if tv.as_f64().is_some_and(|x| !x.is_finite()) {
        return Ok(Handle::null());
    }
    let f = cx.get(o, "toISOString")?;
    if !f.is_callable() {
        return Err(cx.type_error("toISOString is not a function"));
    }
    cx.call(&f, o, &[])
}

/// `[Symbol.toPrimitive](hint)`: OrdinaryToPrimitive with `toString` first for "string" and
/// "default", `valueOf` first for "number"; any other hint is a TypeError.
pub fn to_primitive(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !this.is_object() {
        return Err(crate::collection::incompatible(cx, "Date.prototype [ @@toPrimitive ]", this));
    }
    let hint = args.get(0);
    let hint = match hint.as_units() {
        Some(u) if units_are(u, "string") || units_are(u, "default") => Hint::String,
        Some(u) if units_are(u, "number") => Hint::Number,
        _ => {
            let text = message_text(cx, hint)?;
            return Err(cx.type_error(&format!("Invalid hint: {text}")));
        }
    };
    cx.ordinary_to_primitive(this, hint)
}

/// Whether a string's units are the ASCII `text`.
fn units_are(u: tsundere_core::native::Units, text: &str) -> bool {
    u.len() == text.len() && text.bytes().enumerate().all(|(i, b)| u.at(i) == b as u16)
}
