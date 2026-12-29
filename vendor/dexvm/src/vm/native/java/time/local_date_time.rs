//! java.time.LocalDateTime host shims. Represented the same way as
//! ZonedDateTime — a UTC `Native::EpochMillis` payload, no real zone/offset.

use super::super::civil::{zone_offset_at, DAY_MS};
use super::date_time_formatter::{parse_with, text_error};
use crate::vm::native::*;

pub(crate) fn ldt_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let formatter = lazy_iso_local_date_time(vm);
    ldt_parse_with_formatter(vm, &[args[0], formatter])
}

pub(crate) fn ldt_parse_with_formatter(vm: &mut Vm, args: &[JValue]) -> R {
    let (fields, _, strict) = parse_with(vm, args[0], args[1])?;
    match (fields.epoch_day(strict), fields.milli_of_day()) {
        (Some(days), Some(time)) => {
            let millis = days * DAY_MS + time;
            alloc(vm, "Ljava/time/LocalDateTime;", Native::EpochMillis(millis))
        }
        _ => Err(text_error(vm, args[0])),
    }
}

pub(crate) fn ldt_at_zone(vm: &mut Vm, args: &[JValue]) -> R {
    let local = match payload(vm, args[0]) {
        Some(Native::EpochMillis(m)) => *m,
        _ => return Err(npe(vm)),
    };
    let utc = local - super::zone_id::offset_of(vm, args[1], local);
    super::zoned_date_time::zoned_alloc(vm, "Ljava/time/ZonedDateTime;", utc, args[1])
}

/// The wall clock in the zone that is the first argument, or in UTC.
pub(super) fn local_now(vm: &Vm, args: &[JValue]) -> i64 {
    let now = now_millis();
    let zone = args.first().map(|zone| super::zone_id::id_of(vm, *zone));
    now + zone.map_or(0, |zone| zone_offset_at(&zone, now))
}

fn ldt_get_year(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::EpochMillis(m)) => Ok(JValue::Int(civil_components(*m).0 as i32)),
        _ => Err(npe(vm)),
    }
}

/// `LocalDateTime.now()` (any overload): the wall clock in the given zone, or UTC.
pub(crate) fn ldt_now(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = local_now(vm, args);
    alloc(vm, "Ljava/time/LocalDateTime;", Native::EpochMillis(millis))
}

/// Native methods for Ljava/time/LocalDateTime;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Ljava/time/LocalDateTime;",
        "getYear",
        "()I",
        true,
        ldt_get_year
    ),
    ne!(
        "Ljava/time/LocalDateTime;",
        "now",
        "()Ljava/time/LocalDateTime;",
        false,
        ldt_now
    ),
    ne!(
        "Ljava/time/LocalDateTime;",
        "now",
        "(Ljava/time/ZoneId;)Ljava/time/LocalDateTime;",
        false,
        ldt_now
    ),
    ne!(
        "Ljava/time/LocalDateTime;",
        "now",
        "(Ljava/time/Clock;)Ljava/time/LocalDateTime;",
        false,
        ldt_now
    ),
    ne!(
        "Ljava/time/LocalDateTime;",
        "parse",
        "(Ljava/lang/CharSequence;)Ljava/time/LocalDateTime;",
        false,
        ldt_parse
    ),
    ne!(
        "Ljava/time/LocalDateTime;",
        "parse",
        "(Ljava/lang/CharSequence;Ljava/time/format/DateTimeFormatter;)Ljava/time/LocalDateTime;",
        false,
        ldt_parse_with_formatter
    ),
    ne!(
        "Ljava/time/LocalDateTime;",
        "atZone",
        "(Ljava/time/ZoneId;)Ljava/time/ZonedDateTime;",
        true,
        ldt_at_zone
    ),
];
