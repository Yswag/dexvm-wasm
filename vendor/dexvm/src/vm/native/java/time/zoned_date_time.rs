//! java.time.ZonedDateTime, OffsetDateTime and LocalDateTime arithmetic. The
//! first two hold the instant and their zone (in the field `zone`), the last
//! one its wall clock time as if it were UTC; the same helpers back all three.

use super::super::civil::{components, compose, zone_offset_at, zone_offset_ms, DAY_MS};
use super::date_time_formatter::{format_temporal, parse_with, text_error, zone_of_temporal};
use super::pattern::{offset_id, zoned_text};
use crate::vm::native::*;

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: i32) -> i32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 31,
    }
}

/// Composes a wall-clock time from a total month count (allowing arbitrary
/// year/month rolls), clamping `day` to the target month's length.
fn compose_year_month(
    total_months: i64,
    day: i32,
    hour: i32,
    minute: i32,
    second: i32,
    milli: i32,
) -> i64 {
    let year = total_months.div_euclid(12);
    let month0 = total_months.rem_euclid(12);
    let y = year as i32;
    let m = month0 as i32 + 1;
    let clamped = day.min(days_in_month(y, m));
    compose(y, month0 as i32, clamped, hour, minute, second, milli)
}

pub(super) fn zoned_alloc(vm: &mut Vm, class: &str, utc: i64, zone: JValue) -> R {
    let object = alloc(vm, class, Native::EpochMillis(utc))?;
    vm.instance_field_set(object.as_obj(), "zone", zone);
    Ok(object)
}

/// What the clock shows: the payload of a local date-time, else shifted into the
/// zone.
fn local_of(vm: &mut Vm, v: JValue) -> Result<i64, NatErr> {
    let millis = millis_of(vm, v).ok_or_else(|| npe(vm))?;
    Ok(match zone_of_temporal(vm, v) {
        Some(zone) => millis + zone_offset_at(&zone, millis),
        None => millis,
    })
}

/// `like` with another payload.
fn with_millis(vm: &mut Vm, like: JValue, millis: i64) -> R {
    let class = class_desc_of(vm, like);
    let zone = vm.instance_field(like.as_obj(), "zone").unwrap_or(JValue::Null);
    zoned_alloc(vm, &class, millis, zone)
}

/// `like` with its clock showing `local`.
fn with_local(vm: &mut Vm, like: JValue, local: i64) -> R {
    let offset = zone_of_temporal(vm, like).map_or(0, |zone| zone_offset_ms(&zone, local));
    with_millis(vm, like, local - offset)
}

fn zdt_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = millis_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let zone = zone_of_temporal(vm, args[0]).unwrap_or_default();
    Ok(new_str(vm, &zoned_text(millis, &zone)))
}

fn millis_of(vm: &Vm, v: JValue) -> Option<i64> {
    match payload(vm, v) {
        Some(Native::EpochMillis(m)) => Some(*m),
        _ => None,
    }
}

pub(crate) fn zdt_to_instant(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = millis_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    alloc(vm, "Ljava/time/Instant;", Native::EpochMillis(millis))
}

pub(crate) fn zdt_to_epoch_second(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = millis_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    Ok(JValue::Long(millis.div_euclid(1000)))
}

// wasm: ZonedDateTime / OffsetDateTime / LocalDateTime -> LocalDate
pub(crate) fn zdt_to_local_date(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = local_of(vm, args[0])?;
    let days = millis.div_euclid(DAY_MS);
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days))
}

// wasm: ZonedDateTime / OffsetDateTime -> LocalDateTime
pub(crate) fn zdt_to_local_date_time(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = local_of(vm, args[0])?;
    alloc(vm, "Ljava/time/LocalDateTime;", Native::EpochMillis(millis))
}

pub(crate) fn zdt_now_zoned(vm: &mut Vm, args: &[JValue]) -> R {
    now_in(vm, "Ljava/time/ZonedDateTime;", args)
}

fn now_in(vm: &mut Vm, class: &str, args: &[JValue]) -> R {
    let zone = args.first().copied().unwrap_or(JValue::Null);
    zoned_alloc(vm, class, now_millis(), zone)
}

pub(crate) fn zdt_now_offset(vm: &mut Vm, args: &[JValue]) -> R {
    now_in(vm, "Ljava/time/OffsetDateTime;", args)
}

pub(crate) fn zdt_get_year(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = local_of(vm, args[0])?;
    Ok(JValue::Int(components(millis).0))
}

fn class_desc_of(vm: &Vm, v: JValue) -> String {
    match v {
        JValue::Obj(id) => {
            let class = vm.arena.objects[id as usize].class;
            vm.str_of(vm.classes[class as usize].descriptor).to_string()
        }
        _ => "Ljava/time/ZonedDateTime;".to_string(),
    }
}

/// Adds to the date and keeps the wall clock time.
fn add_days(vm: &mut Vm, args: &[JValue], days: i64) -> R {
    let local = local_of(vm, args[0])?;
    let amount = long_of(vm, args[1]) * days;
    with_local(vm, args[0], local + amount * DAY_MS)
}

/// Adds elapsed time.
fn add_millis(vm: &mut Vm, args: &[JValue], unit: i64) -> R {
    let millis = millis_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let amount = long_of(vm, args[1]) * unit;
    with_millis(vm, args[0], millis + amount)
}

fn delta_field(vm: &mut Vm, args: &[JValue], sign: i64, field: FieldUnit) -> R {
    let local = local_of(vm, args[0])?;
    let unit = match field {
        FieldUnit::Months => 1,
        FieldUnit::Years => 12,
    };
    let months = sign * long_of(vm, args[1]) * unit;
    let (year, month, day, hour, minute, second, milli) = components(local);
    let total = i64::from(year) * 12 + i64::from(month - 1) + months;
    let updated = compose_year_month(total, day, hour, minute, second, milli);
    with_local(vm, args[0], updated)
}

enum FieldUnit {
    Months,
    Years,
}

pub(crate) fn zdt_plus_days(vm: &mut Vm, args: &[JValue]) -> R {
    add_days(vm, args, 1)
}
pub(crate) fn zdt_minus_days(vm: &mut Vm, args: &[JValue]) -> R {
    add_days(vm, args, -1)
}
pub(crate) fn zdt_minus_hours(vm: &mut Vm, args: &[JValue]) -> R {
    add_millis(vm, args, -3_600_000)
}
pub(crate) fn zdt_minus_minutes(vm: &mut Vm, args: &[JValue]) -> R {
    add_millis(vm, args, -60_000)
}
pub(crate) fn zdt_minus_seconds(vm: &mut Vm, args: &[JValue]) -> R {
    add_millis(vm, args, -1_000)
}
pub(crate) fn zdt_minus_weeks(vm: &mut Vm, args: &[JValue]) -> R {
    add_days(vm, args, -7)
}
pub(crate) fn zdt_minus_months(vm: &mut Vm, args: &[JValue]) -> R {
    delta_field(vm, args, -1, FieldUnit::Months)
}
pub(crate) fn zdt_minus_years(vm: &mut Vm, args: &[JValue]) -> R {
    delta_field(vm, args, -1, FieldUnit::Years)
}
pub(crate) fn zdt_plus_months(vm: &mut Vm, args: &[JValue]) -> R {
    delta_field(vm, args, 1, FieldUnit::Months)
}
pub(crate) fn zdt_plus_years(vm: &mut Vm, args: &[JValue]) -> R {
    delta_field(vm, args, 1, FieldUnit::Years)
}

/// wasm: `minus(amount, ChronoUnit)`.
pub(crate) fn zdt_minus_unit(vm: &mut Vm, args: &[JValue]) -> R {
    let unit = match payload(vm, args[2]) {
        Some(Native::Str(s)) => s.clone(),
        _ => return Err(npe(vm)),
    };
    let minus = match unit.as_str() {
        "SECONDS" => zdt_minus_seconds,
        "MINUTES" => zdt_minus_minutes,
        "HOURS" => zdt_minus_hours,
        "DAYS" => zdt_minus_days,
        "WEEKS" => zdt_minus_weeks,
        "MONTHS" => zdt_minus_months,
        "YEARS" => zdt_minus_years,
        _ => return Err(uoe(vm, format!("Unsupported unit: {unit}"))),
    };
    minus(vm, args)
}

pub(crate) fn zdt_truncated_to(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = local_of(vm, args[0])?;
    let unit = match payload(vm, args[1]) {
        Some(Native::Str(s)) => s.clone(),
        _ => "DAYS".to_string(),
    };
    let truncated = match unit.as_str() {
        "DAYS" => millis.div_euclid(DAY_MS) * DAY_MS,
        "HOURS" => millis.div_euclid(3_600_000) * 3_600_000,
        "MINUTES" => millis.div_euclid(60_000) * 60_000,
        "SECONDS" => millis.div_euclid(1_000) * 1_000,
        _ => millis,
    };
    with_local(vm, args[0], truncated)
}

/// `ZonedDateTime.parse(text, formatter)`.
pub(crate) fn zdt_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let (fields, formatter_zone, strict) = parse_with(vm, args[0], args[1])?;
    let (Some(days), Some(time)) = (fields.epoch_day(strict), fields.milli_of_day()) else {
        return Err(text_error(vm, args[0]));
    };
    let local = days * DAY_MS + time;
    let (zone, offset) = match (fields.zone, fields.offset) {
        (Some(zone), offset) => {
            let offset = offset.unwrap_or_else(|| zone_offset_ms(&zone, local));
            (zone, offset)
        }
        (None, Some(offset)) => (offset_id(offset), offset),
        (None, None) if !formatter_zone.is_empty() => {
            let offset = zone_offset_ms(&formatter_zone, local);
            (formatter_zone, offset)
        }
        _ => return Err(text_error(vm, args[0])),
    };
    let zone = alloc(vm, "Ljava/time/ZoneId;", Native::Str(zone))?;
    zoned_alloc(vm, "Ljava/time/ZonedDateTime;", local - offset, zone)
}

/// `ZonedDateTime.format(formatter)`, `LocalDateTime.format`, `LocalDate.format`.
fn temporal_format(vm: &mut Vm, args: &[JValue]) -> R {
    format_temporal(vm, args[1], args[0])
}

/// Native methods for Ljava/time/chrono/ChronoZonedDateTime;,
/// Ljava/time/ZonedDateTime; and Ljava/time/OffsetDateTime; (all share the
/// same UTC-epoch-millis representation).
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Ljava/time/ZonedDateTime;", "toString", "()Ljava/lang/String;", true, zdt_to_string),
    ne!("Ljava/time/OffsetDateTime;", "toString", "()Ljava/lang/String;", true, zdt_to_string),
    ne!("Ljava/time/ZonedDateTime;", "minus", "(JLjava/time/temporal/TemporalUnit;)Ljava/time/ZonedDateTime;", true, zdt_minus_unit),
    ne!("Ljava/time/LocalDateTime;", "minusDays", "(J)Ljava/time/LocalDateTime;", true, zdt_minus_days),
    ne!("Ljava/time/LocalDateTime;", "truncatedTo", "(Ljava/time/temporal/TemporalUnit;)Ljava/time/LocalDateTime;", true, zdt_truncated_to),
    ne!(
        "Ljava/time/chrono/ChronoZonedDateTime;",
        "toInstant",
        "()Ljava/time/Instant;",
        true,
        zdt_to_instant
    ),
    ne!(
        "Ljava/time/chrono/ChronoZonedDateTime;",
        "toEpochSecond",
        "()J",
        true,
        zdt_to_epoch_second
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "toInstant",
        "()Ljava/time/Instant;",
        true,
        zdt_to_instant
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "toEpochSecond",
        "()J",
        true,
        zdt_to_epoch_second
    ),
    // wasm:
    ne!(
        "Ljava/time/ZonedDateTime;",
        "toLocalDate",
        "()Ljava/time/LocalDate;",
        true,
        zdt_to_local_date
    ),
    // wasm:
    ne!(
        "Ljava/time/ZonedDateTime;",
        "toLocalDateTime",
        "()Ljava/time/LocalDateTime;",
        true,
        zdt_to_local_date_time
    ),
    // wasm:
    ne!(
        "Ljava/time/chrono/ChronoZonedDateTime;",
        "toLocalDate",
        "()Ljava/time/chrono/ChronoLocalDate;",
        true,
        zdt_to_local_date
    ),
    // wasm:
    ne!(
        "Ljava/time/OffsetDateTime;",
        "toLocalDate",
        "()Ljava/time/LocalDate;",
        true,
        zdt_to_local_date
    ),
    // wasm:
    ne!(
        "Ljava/time/OffsetDateTime;",
        "toLocalDateTime",
        "()Ljava/time/LocalDateTime;",
        true,
        zdt_to_local_date_time
    ),
    // wasm:
    ne!(
        "Ljava/time/LocalDateTime;",
        "toLocalDate",
        "()Ljava/time/LocalDate;",
        true,
        zdt_to_local_date
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "format",
        "(Ljava/time/format/DateTimeFormatter;)Ljava/lang/String;",
        true,
        temporal_format
    ),
    ne!(
        "Ljava/time/LocalDateTime;",
        "format",
        "(Ljava/time/format/DateTimeFormatter;)Ljava/lang/String;",
        true,
        temporal_format
    ),
    ne!(
        "Ljava/time/LocalDate;",
        "format",
        "(Ljava/time/format/DateTimeFormatter;)Ljava/lang/String;",
        true,
        temporal_format
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "now",
        "()Ljava/time/ZonedDateTime;",
        false,
        zdt_now_zoned
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "now",
        "(Ljava/time/ZoneId;)Ljava/time/ZonedDateTime;",
        false,
        zdt_now_zoned
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "getYear",
        "()I",
        true,
        zdt_get_year
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "plusDays",
        "(J)Ljava/time/ZonedDateTime;",
        true,
        zdt_plus_days
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "minusDays",
        "(J)Ljava/time/ZonedDateTime;",
        true,
        zdt_minus_days
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "minusHours",
        "(J)Ljava/time/ZonedDateTime;",
        true,
        zdt_minus_hours
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "minusMinutes",
        "(J)Ljava/time/ZonedDateTime;",
        true,
        zdt_minus_minutes
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "minusSeconds",
        "(J)Ljava/time/ZonedDateTime;",
        true,
        zdt_minus_seconds
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "minusWeeks",
        "(J)Ljava/time/ZonedDateTime;",
        true,
        zdt_minus_weeks
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "minusMonths",
        "(J)Ljava/time/ZonedDateTime;",
        true,
        zdt_minus_months
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "minusYears",
        "(J)Ljava/time/ZonedDateTime;",
        true,
        zdt_minus_years
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "plusMonths",
        "(J)Ljava/time/ZonedDateTime;",
        true,
        zdt_plus_months
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "plusYears",
        "(J)Ljava/time/ZonedDateTime;",
        true,
        zdt_plus_years
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "truncatedTo",
        "(Ljava/time/temporal/TemporalUnit;)Ljava/time/ZonedDateTime;",
        true,
        zdt_truncated_to
    ),
    ne!(
        "Ljava/time/ZonedDateTime;",
        "parse",
        "(Ljava/lang/CharSequence;Ljava/time/format/DateTimeFormatter;)Ljava/time/ZonedDateTime;",
        false,
        zdt_parse
    ),
    ne!(
        "Ljava/time/OffsetDateTime;",
        "toInstant",
        "()Ljava/time/Instant;",
        true,
        zdt_to_instant
    ),
    ne!(
        "Ljava/time/OffsetDateTime;",
        "now",
        "(Ljava/time/ZoneId;)Ljava/time/OffsetDateTime;",
        false,
        zdt_now_offset
    ),
    ne!(
        "Ljava/time/OffsetDateTime;",
        "minusHours",
        "(J)Ljava/time/OffsetDateTime;",
        true,
        zdt_minus_hours
    ),
    ne!(
        "Ljava/time/OffsetDateTime;",
        "minusMinutes",
        "(J)Ljava/time/OffsetDateTime;",
        true,
        zdt_minus_minutes
    ),
    ne!(
        "Ljava/time/OffsetDateTime;",
        "minusSeconds",
        "(J)Ljava/time/OffsetDateTime;",
        true,
        zdt_minus_seconds
    ),
];
