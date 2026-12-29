//! java.time.format.DateTimeFormatter host shims: DateTimeFormatter.ofPattern
//! + Locale.ROOT.

use super::super::civil::{zone_offset_at, DAY_MS};
use super::pattern::{format, parse, Fields, Style, FRACTION, GMT_OFFSET};
use crate::vm::native::*;

pub(crate) fn dtf_of_pattern(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern = jstr(vm, args[0])?;
    alloc(
        vm,
        "Ljava/time/format/DateTimeFormatter;",
        Native::DateFormatter {
            pattern,
            zone: String::new(),
        },
    )
}

pub(crate) fn dtf_tostring(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern = match payload(vm, args[0]) {
        Some(Native::DateFormatter { pattern, .. }) => pattern.clone(),
        _ => return Err(npe(vm)),
    };
    Ok(new_str(vm, &pattern))
}

/// wasm: `parseCaseInsensitive()` is a no-op for the ASCII, fixed-pattern
/// formatter — return `this` so callers can chain.
pub(crate) fn dtf_parse_case_insensitive(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}

/// `withLocale` doesn't affect this simplified (ASCII, fixed-pattern)
/// formatter — returns `this` for chaining.
pub(crate) fn dtf_with_locale(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}

pub(crate) fn dtf_of_localized_date(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Ljava/time/format/DateTimeFormatter;",
        Native::DateFormatter {
            pattern: "yyyy-MM-dd".to_string(),
            zone: String::new(),
        },
    )
}

pub(crate) fn dtf_format(vm: &mut Vm, args: &[JValue]) -> R {
    format_temporal(vm, args[0], args[1])
}

/// Renders a temporal: in the formatter's zone if it has one, else in its own.
pub(super) fn format_temporal(vm: &mut Vm, formatter: JValue, temporal: JValue) -> R {
    let (pattern, zone) = match payload(vm, formatter) {
        Some(Native::DateFormatter { pattern, zone }) => (pattern.clone(), zone.clone()),
        _ => return Err(npe(vm)),
    };
    let millis = match payload(vm, temporal) {
        Some(Native::LocalDay(days)) => *days * DAY_MS,
        Some(Native::EpochMillis(millis)) => *millis,
        _ => return Err(npe(vm)),
    };
    let text = match zone_of_temporal(vm, temporal) {
        None => format(&pattern, millis, 0, ""),
        Some(own) => {
            let zone = if zone.is_empty() { own } else { zone };
            let offset = zone_offset_at(&zone, millis);
            format(&pattern, millis + offset, offset, &zone)
        }
    };
    Ok(new_str(vm, &text))
}

/// The zone of an instant or a zoned date-time; `None` for local ones, whose
/// payload is a wall clock time.
pub(super) fn zone_of_temporal(vm: &Vm, temporal: JValue) -> Option<String> {
    let JValue::Obj(id) = temporal else {
        return None;
    };
    match vm.class_desc_str(obj_class(vm, id)).as_str() {
        "java.time.Instant" => Some("Z".into()),
        "java.time.ZonedDateTime" | "java.time.OffsetDateTime" => {
            let zone = vm.instance_field(id, "zone").unwrap_or(JValue::Null);
            Some(super::zone_id::id_of(vm, zone))
        }
        _ => None,
    }
}

/// Reads `text` with a formatter; also returns the formatter's zone and whether
/// it is one of the strict predefined ones, which alone are written with `uuuu`.
pub(super) fn parse_with(
    vm: &mut Vm,
    text: JValue,
    formatter: JValue,
) -> Result<(Fields, String, bool), NatErr> {
    let text = charseq_of(vm, text)?;
    let (pattern, zone) = match payload(vm, formatter) {
        Some(Native::DateFormatter { pattern, zone }) => (pattern.clone(), zone.clone()),
        _ => return Err(npe(vm)),
    };
    match parse(&text, &pattern, 0, Style::Time) {
        Some((fields, _)) => Ok((fields, zone, pattern.contains("uuuu"))),
        None => Err(parse_error(vm, &text)),
    }
}

pub(super) fn parse_error(vm: &mut Vm, text: &str) -> NatErr {
    let class = "Ljava/time/format/DateTimeParseException;";
    let message = format!("Text '{text}' could not be parsed");
    NatErr::Throw(vm.throwable_of(class, message))
}

/// The error for a text that lacks a field its type needs, or has one out of
/// range.
pub(super) fn text_error(vm: &mut Vm, text: JValue) -> NatErr {
    match charseq_of(vm, text) {
        Ok(text) => parse_error(vm, &text),
        Err(e) => e,
    }
}

/// wasm: materializer for the JDK's predefined formatter constants; 1.6
/// sources read `DateTimeFormatter.ISO_LOCAL_DATE` & co. as static fields.
fn dtf_pattern(vm: &mut Vm, pattern: &str, zone: &str) -> JValue {
    alloc(
        vm,
        "Ljava/time/format/DateTimeFormatter;",
        Native::DateFormatter {
            pattern: pattern.to_string(),
            zone: zone.to_string(),
        },
    )
    .unwrap_or(JValue::Null)
}

pub(crate) fn lazy_iso_local_date(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "uuuu-MM-dd", "")
}
pub(crate) fn lazy_iso_local_time(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, &format!("HH:mm[:ss{FRACTION}]"), "")
}
pub(crate) fn lazy_iso_local_date_time(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, &format!("uuuu-MM-dd'T'HH:mm[:ss{FRACTION}]"), "")
}
pub(crate) fn lazy_iso_offset_date(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "uuuu-MM-ddXXX", "")
}
pub(crate) fn lazy_iso_offset_time(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, &format!("HH:mm[:ss{FRACTION}]XXX"), "")
}
pub(crate) fn lazy_iso_offset_date_time(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, &format!("uuuu-MM-dd'T'HH:mm[:ss{FRACTION}]XXX"), "")
}
pub(crate) fn lazy_iso_zoned_date_time(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, &format!("uuuu-MM-dd'T'HH:mm[:ss{FRACTION}]XXX['['VV']']"), "")
}
pub(crate) fn lazy_iso_instant(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, &format!("uuuu-MM-dd'T'HH:mm[:ss{FRACTION}]X"), "Z")
}
pub(crate) fn lazy_iso_date_time(vm: &mut Vm) -> JValue {
    let pattern = format!("uuuu-MM-dd'T'HH:mm[:ss{FRACTION}][XXX]['['VV']']");
    dtf_pattern(vm, &pattern, "")
}
pub(crate) fn lazy_basic_iso_date(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "uuuuMMdd", "")
}
pub(crate) fn lazy_iso_ordinal_date(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "uuuu-DDD", "")
}
pub(crate) fn lazy_iso_week_date(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "YYYY-'W'ww-e", "")
}
pub(crate) fn lazy_rfc_1123_date_time(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, &format!("[EEE, ]d MMM yyyy HH:mm[:ss] {GMT_OFFSET}"), "")
}

/// `DateTimeFormatter.withZone(zone)`.
fn dtf_with_zone(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern = match payload(vm, args[0]) {
        Some(Native::DateFormatter { pattern, .. }) => pattern.clone(),
        _ => return Err(npe(vm)),
    };
    let zone = match payload(vm, args[1]) {
        Some(Native::Str(id)) => id.clone(),
        _ => String::new(),
    };
    alloc(
        vm,
        "Ljava/time/format/DateTimeFormatter;",
        Native::DateFormatter { pattern, zone },
    )
}

/// `DateTimeFormatter.getZone()`: null unless set with `withZone`.
fn dtf_get_zone(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::DateFormatter { zone, .. }) if !zone.is_empty() => {
            let id = zone.clone();
            alloc(vm, "Ljava/time/ZoneId;", Native::Str(id))
        }
        Some(Native::DateFormatter { .. }) => Ok(JValue::Null),
        _ => Err(npe(vm)),
    }
}

/// Native methods for Ljava/time/format/DateTimeFormatter;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Ljava/time/format/DateTimeFormatter;", "ofPattern", "(Ljava/lang/String;)Ljava/time/format/DateTimeFormatter;", false, dtf_of_pattern),
    ne!(
        "Ljava/time/format/DateTimeFormatter;",
        "ofPattern",
        "(Ljava/lang/String;Ljava/util/Locale;)Ljava/time/format/DateTimeFormatter;",
        false,
        dtf_of_pattern
    ),
    ne!(
        "Ljava/time/format/DateTimeFormatter;",
        "parseCaseInsensitive",
        "()Ljava/time/format/DateTimeFormatter;",
        true,
        dtf_parse_case_insensitive
    ),
    ne!(
        "Ljava/time/format/DateTimeFormatter;",
        "toString",
        "()Ljava/lang/String;",
        true,
        dtf_tostring
    ),
    ne!(
        "Ljava/time/format/DateTimeFormatter;",
        "withLocale",
        "(Ljava/util/Locale;)Ljava/time/format/DateTimeFormatter;",
        true,
        dtf_with_locale
    ),
    ne!(
        "Ljava/time/format/DateTimeFormatter;",
        "ofLocalizedDate",
        "(Ljava/time/format/FormatStyle;)Ljava/time/format/DateTimeFormatter;",
        false,
        dtf_of_localized_date
    ),
    ne!(
        "Ljava/time/format/DateTimeFormatter;",
        "format",
        "(Ljava/time/temporal/TemporalAccessor;)Ljava/lang/String;",
        true,
        dtf_format
    ),
    ne!(
        "Ljava/time/format/DateTimeFormatter;",
        "withZone",
        "(Ljava/time/ZoneId;)Ljava/time/format/DateTimeFormatter;",
        true,
        dtf_with_zone
    ),
    ne!(
        "Ljava/time/format/DateTimeFormatter;",
        "getZone",
        "()Ljava/time/ZoneId;",
        true,
        dtf_get_zone
    ),
];

