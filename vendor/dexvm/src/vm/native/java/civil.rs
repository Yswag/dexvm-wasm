//! Shared proleptic-Gregorian civil-date arithmetic (Howard Hinnant's
//! algorithm), used by the java.time shims to break epoch millis into
//! year/month/day/... components and back, entirely in UTC (no DST).

pub(crate) const DAY_MS: i64 = 86_400_000;

pub(crate) fn days_from_civil(mut year: i32, month: i32, day: i32) -> i64 {
    year -= i32::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let shifted_month = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * shifted_month + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    i64::from(era * 146_097 + doe - 719_468)
}

pub(crate) fn civil_from_days(days: i64) -> (i32, i32, i32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year as i32, month as i32, day as i32)
}

/// (year, month 1-12, day, hour, minute, second, milli) for a UTC epoch-millis instant.
pub(crate) fn components(millis: i64) -> (i32, i32, i32, i32, i32, i32, i32) {
    let days = millis.div_euclid(DAY_MS);
    let day_ms = millis.rem_euclid(DAY_MS);
    let (year, month, day) = civil_from_days(days);
    let hour = (day_ms / 3_600_000) as i32;
    let minute = (day_ms % 3_600_000 / 60_000) as i32;
    let second = (day_ms % 60_000 / 1_000) as i32;
    let milli = (day_ms % 1_000) as i32;
    (year, month, day, hour, minute, second, milli)
}

/// Inverse of `components`: `month0` is a zero-based, unbounded month offset
/// from January of `year` (so passing -1 rolls back into December of the
/// previous year) — this is what lets month/year arithmetic just add deltas
/// and let this function normalize the carry.
pub(crate) fn compose(
    year: i32,
    month0: i32,
    day: i32,
    hour: i32,
    minute: i32,
    second: i32,
    milli: i32,
) -> i64 {
    let year = year + month0.div_euclid(12);
    let month = month0.rem_euclid(12) + 1;
    days_from_civil(year, month, day) * DAY_MS
        + i64::from(hour) * 3_600_000
        + i64::from(minute) * 60_000
        + i64::from(second) * 1_000
        + i64::from(milli)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_roundtrip_handles_leap_days_and_pre_epoch_dates() {
        for date in [(1970, 1, 1), (2024, 2, 29), (1969, 12, 31), (2000, 1, 1)] {
            assert_eq!(
                civil_from_days(days_from_civil(date.0, date.1, date.2)),
                date
            );
        }
    }
}

/// When clocks go forward, as the current rules have it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Dst {
    Never,
    /// Last Sunday of March to last Sunday of October, at 01:00 UTC.
    Europe,
    /// Second Sunday of March to first Sunday of November, at 02:00.
    America,
    /// First Sunday of October to first Sunday of April, at 02:00 standard time.
    Australia,
    /// Last Sunday of September to first Sunday of April, at 02:00 standard time.
    NewZealand,
}

/// Region ids by DST rule and standard offset in minutes. There is no tz
/// database; any other region counts as UTC.
const ZONES: &[(Dst, i64, &str)] = &[
    (
        Dst::Never,
        480,
        "Asia/Shanghai Asia/Chongqing Asia/Harbin Asia/Taipei Asia/Hong_Kong Asia/Macau \
         Asia/Singapore Asia/Kuala_Lumpur Asia/Manila Australia/Perth PRC CTT ROC \
         Hongkong Singapore",
    ),
    (Dst::Never, 540, "Asia/Tokyo Asia/Seoul Japan JST KST ROK"),
    (Dst::Never, 420, "Asia/Ho_Chi_Minh Asia/Saigon Asia/Bangkok Asia/Jakarta"),
    (Dst::Never, 330, "Asia/Kolkata Asia/Calcutta"),
    (Dst::Never, 345, "Asia/Kathmandu"),
    (Dst::Never, 390, "Asia/Yangon"),
    (Dst::Never, 360, "Asia/Dhaka Asia/Urumqi"),
    (Dst::Never, 300, "Asia/Karachi Asia/Tashkent"),
    (Dst::Never, 240, "Asia/Dubai"),
    (Dst::Never, 210, "Asia/Tehran"),
    (
        Dst::Never,
        180,
        "Asia/Riyadh Asia/Baghdad Europe/Moscow Europe/Istanbul Europe/Minsk \
         Africa/Nairobi",
    ),
    (Dst::Never, 120, "Africa/Johannesburg"),
    (Dst::Never, 60, "Africa/Lagos"),
    (Dst::Never, 600, "Australia/Brisbane"),
    (Dst::Europe, 0, "Europe/London Europe/Dublin Europe/Lisbon GB WET"),
    (
        Dst::Europe,
        60,
        "Europe/Paris Europe/Berlin Europe/Madrid Europe/Rome Europe/Amsterdam \
         Europe/Brussels Europe/Vienna Europe/Warsaw Europe/Prague Europe/Budapest \
         Europe/Zurich Europe/Stockholm Europe/Oslo Europe/Copenhagen Europe/Belgrade \
         CET MET ECT",
    ),
    (
        Dst::Europe,
        120,
        "Europe/Kiev Europe/Kyiv Europe/Athens Europe/Helsinki Europe/Bucharest \
         Europe/Sofia EET",
    ),
    (Dst::America, -240, "America/Halifax"),
    (Dst::America, -300, "America/New_York America/Toronto America/Detroit US/Eastern EST5EDT"),
    (Dst::America, -360, "America/Chicago US/Central CST6CDT CST"),
    (Dst::America, -420, "America/Denver US/Mountain MST7MDT"),
    (Dst::America, -480, "America/Los_Angeles America/Vancouver US/Pacific PST8PDT PST"),
    (Dst::America, -540, "America/Anchorage"),
    (Dst::Never, -180, "America/Sao_Paulo America/Argentina/Buenos_Aires America/Buenos_Aires"),
    (Dst::Never, -240, "America/Caracas EDT"),
    (Dst::Never, -300, "America/Bogota America/Lima EST CDT"),
    (Dst::Never, -360, "America/Mexico_City MDT"),
    (Dst::Never, -420, "America/Phoenix MST PDT"),
    (Dst::Never, -600, "Pacific/Honolulu HST"),
    (Dst::Australia, 600, "Australia/Sydney Australia/Melbourne"),
    (Dst::NewZealand, 720, "Pacific/Auckland"),
];

/// Epoch day of the `nth` Sunday of a month, or of the last one for 0.
fn sunday(year: i32, month: i32, nth: i64) -> i64 {
    let on_or_after = |day: i64| day + (3 - day).rem_euclid(7);
    if nth == 0 {
        on_or_after(days_from_civil(year, month + 1, 1) - 7)
    } else {
        on_or_after(days_from_civil(year, month, 1)) + 7 * (nth - 1)
    }
}

/// Whether DST is on at `standard`, a time on the zone's standard clock.
fn is_dst(rule: Dst, standard: i64, standard_offset: i64) -> bool {
    let year = civil_from_days(standard.div_euclid(DAY_MS)).0;
    let at = |month, nth, hour: i64| sunday(year, month, nth) * DAY_MS + hour * 3_600_000;
    match rule {
        Dst::Never => false,
        Dst::Europe => (at(3, 0, 1)..at(10, 0, 1)).contains(&(standard - standard_offset)),
        // The clock shows 02:00 in November, which is 01:00 standard time.
        Dst::America => (at(3, 2, 2)..at(11, 1, 1)).contains(&standard),
        Dst::Australia => !(at(4, 1, 2)..at(10, 1, 2)).contains(&standard),
        Dst::NewZealand => !(at(4, 1, 2)..at(9, 0, 2)).contains(&standard),
    }
}

/// `GMT+8`, `+08:00` and the like in milliseconds; `None` for a region.
fn fixed_offset(zone: &str) -> Option<i64> {
    let offset = ["UTC", "GMT", "UT"]
        .iter()
        .find_map(|prefix| zone.strip_prefix(prefix))
        .unwrap_or(zone);
    if matches!(offset, "" | "Z" | "0") {
        return Some(0);
    }
    let (sign, digits) = match (offset.strip_prefix('+'), offset.strip_prefix('-')) {
        (Some(digits), _) => (1, digits),
        (_, Some(digits)) => (-1, digits),
        _ => return None,
    };
    let (hours, minutes) = match digits.split_once(':') {
        Some(parts) => parts,
        None if digits.len() == 4 => digits.split_at(2),
        None => (digits, "0"),
    };
    let (hours, minutes) = (hours.parse::<i64>().ok()?, minutes.parse::<i64>().ok()?);
    Some(sign * (hours * 60 + minutes) * 60_000)
}

/// Standard offset and rule of a zone id.
fn zone_rule(zone: &str) -> (i64, Dst) {
    let zone = zone.trim();
    if let Some(offset) = fixed_offset(zone) {
        return (offset, Dst::Never);
    }
    let known = ZONES
        .iter()
        .find(|(_, _, ids)| ids.split_whitespace().any(|id| id == zone));
    match known {
        Some((rule, minutes, _)) => (minutes * 60_000, *rule),
        None => {
            if !zone.starts_with("Etc/") {
                log::warn!("time zone {zone} is unknown and counts as UTC");
            }
            (0, Dst::Never)
        }
    }
}

/// `TimeZone.getRawOffset()`.
pub(crate) fn zone_standard_offset(zone: &str) -> i64 {
    zone_rule(zone).0
}

/// Offset of a zone at an instant.
pub(crate) fn zone_offset_at(zone: &str, utc: i64) -> i64 {
    let (offset, rule) = zone_rule(zone);
    offset + if is_dst(rule, utc + offset, offset) { 3_600_000 } else { 0 }
}

/// Offset of a zone when its clocks show `local`.
pub(crate) fn zone_offset_ms(zone: &str, local: i64) -> i64 {
    let (offset, rule) = zone_rule(zone);
    offset + if is_dst(rule, local - 3_600_000, offset) { 3_600_000 } else { 0 }
}

#[cfg(test)]
mod zone_tests {
    use super::{zone_offset_at, zone_offset_ms};

    #[test]
    fn parses_zone_offsets() {
        for (zone, minutes) in [
            ("Z", 0),
            ("UTC", 0),
            ("Asia/Shanghai", 480),
            ("+08:00", 480),
            ("GMT+8", 480),
            ("GMT-3", -180),
            ("-0330", -210),
            ("Europe/Paris", 60),
        ] {
            assert_eq!(zone_offset_ms(zone, 0), minutes * 60_000, "{zone}");
        }
    }

    #[test]
    fn knows_daylight_saving_time() {
        // Noon on the first of January and of July 2024.
        let (winter, summer) = (1_704_110_400_000, 1_719_835_200_000);
        for (zone, january, july) in [
            ("Europe/Paris", 60, 120),
            ("America/New_York", -300, -240),
            ("Australia/Sydney", 660, 600),
            ("Asia/Tokyo", 540, 540),
        ] {
            assert_eq!(zone_offset_ms(zone, winter), january * 60_000, "{zone}");
            assert_eq!(zone_offset_ms(zone, summer), july * 60_000, "{zone}");
            assert_eq!(zone_offset_at(zone, summer), july * 60_000, "{zone}");
        }
    }
}
