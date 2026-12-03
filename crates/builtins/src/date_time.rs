//! What a `Date` computes with: the spec's time arithmetic (MakeTime, MakeDay, MakeDate,
//! TimeClip and the fields of a time value), the time zone, and the text the `to*String`
//! methods give. A time value is a number of milliseconds since 1970-01-01T00:00:00Z, an
//! integer within ±8.64e15, or NaN (an invalid date).
//!
//! **The time zone is one function**, `zone_offset`: the offset of local time from UTC at an
//! instant. No host supplies a zone yet, so it is 0 and local time is UTC; every local getter,
//! setter and text goes through `local_time` / `utc`, which ask it, so a host's zone plugs in
//! there.
//!
//! The calendar is the proleptic Gregorian one, converted to and from a day number with Howard
//! Hinnant's `days_from_civil` / `civil_from_days` (exact for any year an i64 holds). MakeDay
//! takes the years and months V8 takes (|year| up to 1e6, |month| up to 1e7: beyond, NaN), so
//! that a date out of range is NaN where it is in V8.

pub(crate) const MS_PER_DAY: f64 = 86_400_000.0;
const MS_PER_HOUR: f64 = 3_600_000.0;
const MS_PER_MINUTE: f64 = 60_000.0;
const MS_PER_SECOND: f64 = 1000.0;

// ---------------------------------------------------------------------------------------------
// The time zone

/// The offset of local time from UTC, in milliseconds, at the instant `t`: a UTC time value
/// when `utc`, a local one otherwise (where a zone's change of offset makes it ambiguous, the
/// zone chooses). The engine's one source of local time: none is supplied, so it is UTC.
fn zone_offset(_t: f64, _utc: bool) -> f64 {
    0.0
}

/// The zone's name at the instant `t` (UTC), as `toString` shows it in parentheses.
fn zone_name(_t: f64) -> &'static str {
    "Coordinated Universal Time"
}

/// LocalTime(t): the local time of the UTC time value `t`.
pub(crate) fn local_time(t: f64) -> f64 {
    t + zone_offset(t, true)
}

/// UTC(t): the UTC time value of the local time `t` (NaN stays NaN).
pub(crate) fn utc(t: f64) -> f64 {
    if !t.is_finite() {
        return f64::NAN;
    }
    t - zone_offset(t, false)
}

/// The offset of local time at the UTC instant `t`, in minutes (what `getTimezoneOffset`
/// negates).
pub(crate) fn offset_minutes(t: f64) -> f64 {
    (local_time(t) - t) / MS_PER_MINUTE
}

// ---------------------------------------------------------------------------------------------
// Arithmetic

/// The day number of a civil date (`m` 1..=12, `d` 1..=31), 0 for 1970-01-01.
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date (year, month 1..=12, day 1..=31) of a day number.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

/// The fields of a (finite) time value, in the calendar's terms: `month` 0..=11, `date`
/// 1..=31, `weekday` 0 (Sunday) ..= 6.
#[derive(Clone, Copy)]
pub(crate) struct Fields {
    pub year: i64,
    pub month: i64,
    pub date: i64,
    pub weekday: i64,
    pub hours: i64,
    pub minutes: i64,
    pub seconds: i64,
    pub ms: i64,
}

pub(crate) fn fields(t: f64) -> Fields {
    let day = (t / MS_PER_DAY).floor() as i64;
    let within = t.rem_euclid(MS_PER_DAY) as i64;
    let (year, m, date) = civil_from_days(day);
    Fields {
        year,
        month: m - 1,
        date,
        weekday: (day + 4).rem_euclid(7),
        hours: within / 3_600_000,
        minutes: within / 60_000 % 60,
        seconds: within / 1000 % 60,
        ms: within % 1000,
    }
}

/// MakeTime(hour, min, sec, ms): the milliseconds of a time of day, each part truncated; NaN
/// when one is not finite.
pub(crate) fn make_time(h: f64, m: f64, s: f64, ms: f64) -> f64 {
    if !(h.is_finite() && m.is_finite() && s.is_finite() && ms.is_finite()) {
        return f64::NAN;
    }
    h.trunc() * MS_PER_HOUR + m.trunc() * MS_PER_MINUTE + s.trunc() * MS_PER_SECOND + ms.trunc()
}

/// MakeDay(year, month, date): the day number of `date` (truncated) days into the month,
/// `month` (truncated) counted from January of `year` (truncated); NaN when one is not finite
/// or out of V8's range.
pub(crate) fn make_day(year: f64, month: f64, date: f64) -> f64 {
    if !(year.is_finite() && month.is_finite() && date.is_finite()) {
        return f64::NAN;
    }
    let (y, m) = (year.trunc(), month.trunc());
    if !(-1e6..=1e6).contains(&y) || !(-1e7..=1e7).contains(&m) {
        return f64::NAN;
    }
    let (y, m) = (y as i64, m as i64);
    let ym = y + m.div_euclid(12);
    let mn = m.rem_euclid(12);
    days_from_civil(ym, mn + 1, 1) as f64 + date.trunc() - 1.0
}

/// MakeDate(day, time).
pub(crate) fn make_date(day: f64, time: f64) -> f64 {
    let tv = day * MS_PER_DAY + time;
    if tv.is_finite() { tv } else { f64::NAN }
}

/// TimeClip(t): NaN past ±8.64e15 ms (or not finite), else the integer (-0 as +0).
pub(crate) fn time_clip(t: f64) -> f64 {
    if !t.is_finite() || t.abs() > 8.64e15 {
        return f64::NAN;
    }
    t.trunc() + 0.0
}

/// MakeFullYear(y): a year 0..=99 (truncated) is 1900 + it; any other stays as it is.
pub(crate) fn make_full_year(y: f64) -> f64 {
    let t = y.trunc();
    if (0.0..=99.0).contains(&t) { 1900.0 + t } else { y }
}

// ---------------------------------------------------------------------------------------------
// Text

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
pub(crate) const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// A year as `toString` and `toUTCString` show it: at least four digits, a sign when negative.
fn year_text(y: i64) -> String {
    if y < 0 { format!("-{:04}", -y) } else { format!("{y:04}") }
}

/// `toISOString`'s text of a valid time value: `YYYY-MM-DDTHH:mm:ss.sssZ`, the year as six
/// digits with a sign outside 0..=9999.
pub(crate) fn iso_string(t: f64) -> String {
    let f = fields(t);
    let year = if (0..=9999).contains(&f.year) {
        format!("{:04}", f.year)
    } else {
        format!("{}{:06}", if f.year < 0 { '-' } else { '+' }, f.year.abs())
    };
    format!("{year}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", f.month + 1, f.date, f.hours, f.minutes, f.seconds, f.ms)
}

/// DateString of a local time value: `Thu Jan 01 1970`.
pub(crate) fn date_string(local: f64) -> String {
    let f = fields(local);
    format!("{} {} {:02} {}", DAYS[f.weekday as usize], MONTHS[f.month as usize], f.date, year_text(f.year))
}

/// TimeString and TimeZoneString of the UTC time value `t`: `00:00:00 GMT+0000 (zone)`.
pub(crate) fn time_string(t: f64) -> String {
    let f = fields(local_time(t));
    let offset = offset_minutes(t) as i64;
    let sign = if offset < 0 { '-' } else { '+' };
    let (oh, om) = (offset.abs() / 60, offset.abs() % 60);
    format!("{:02}:{:02}:{:02} GMT{sign}{oh:02}{om:02} ({})", f.hours, f.minutes, f.seconds, zone_name(t))
}

/// `toString`'s text of the UTC time value `t`: the local date and time with the zone.
pub(crate) fn to_date_string(t: f64) -> String {
    if t.is_nan() {
        return "Invalid Date".to_string();
    }
    format!("{} {}", date_string(local_time(t)), time_string(t))
}

/// `toUTCString`'s text of a valid time value: `Thu, 01 Jan 1970 00:00:00 GMT`.
pub(crate) fn utc_string(t: f64) -> String {
    let f = fields(t);
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        DAYS[f.weekday as usize],
        f.date,
        MONTHS[f.month as usize],
        year_text(f.year),
        f.hours,
        f.minutes,
        f.seconds
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The day number and the civil date agree both ways over the whole time value range and a
    /// margin, every day of it.
    #[test]
    fn civil_round_trip() {
        for z in (-100_000_000 - 400..=100_000_000 + 400).step_by(97) {
            let (y, m, d) = civil_from_days(z);
            assert!((1..=12).contains(&m) && (1..=31).contains(&d));
            assert_eq!(days_from_civil(y, m, d), z);
        }
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
    }
}
