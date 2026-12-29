//! java.time.format.DateTimeFormatterBuilder host shim: accumulates a
//! pattern string (same `Native::DateFormatter` payload as
//! `DateTimeFormatter`/`SimpleDateFormat`) and hands it off via
//! `toFormatter`.

use super::pattern::{DEFAULT, TEXT, TEXT_END};
use crate::vm::native::*;

fn builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::DateFormatter { pattern, zone } => {
            pattern.clear();
            zone.clear();
        }
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

fn builder_append_pattern(vm: &mut Vm, args: &[JValue]) -> R {
    let extra = jstr(vm, args[1]).unwrap_or_default();
    let Some(Native::DateFormatter { pattern, .. }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    pattern.push_str(&extra);
    Ok(args[0])
}

/// The pattern letter of a `ChronoField`.
fn field_letter(vm: &Vm, field: JValue) -> Option<char> {
    let Some(Native::Str(name)) = payload(vm, field) else {
        return None;
    };
    Some(match name.as_str() {
        "YEAR" | "YEAR_OF_ERA" => 'y',
        "MONTH_OF_YEAR" => 'M',
        "DAY_OF_MONTH" => 'd',
        "DAY_OF_YEAR" => 'D',
        "HOUR_OF_DAY" => 'H',
        "MINUTE_OF_HOUR" => 'm',
        "SECOND_OF_MINUTE" => 's',
        _ => return None,
    })
}

fn builder_push(vm: &mut Vm, builder: JValue, text: &str) -> R {
    let Some(Native::DateFormatter { pattern, .. }) = payload_mut(vm, builder) else {
        return Err(npe(vm));
    };
    pattern.push_str(text);
    Ok(builder)
}

fn builder_parse_defaulting(vm: &mut Vm, args: &[JValue]) -> R {
    let value = long_of(vm, args[2]);
    match field_letter(vm, args[1]) {
        Some(letter) => builder_push(vm, args[0], &format!("{DEFAULT}{letter}{value}{DEFAULT}")),
        // Fields below a second, which are zero by default anyway.
        None => Ok(args[0]),
    }
}

/// `appendText(field, map)`.
fn builder_append_text(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(letter) = field_letter(vm, args[1]) else {
        return Err(uoe(vm, "appendText is only supported for date and time fields"));
    };
    let mut entries = String::new();
    for (value, text) in map_pairs(vm, args[2])? {
        let (value, text) = (long_of(vm, value), jstr(vm, text)?);
        entries.push_str(&format!("{value}={text}{TEXT_END}"));
    }
    builder_push(vm, args[0], &format!("{TEXT}{letter}{entries}{TEXT}"))
}

fn builder_to_formatter(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern = match payload(vm, args[0]) {
        Some(Native::DateFormatter { pattern, .. }) => pattern.clone(),
        _ => return Err(npe(vm)),
    };
    alloc(
        vm,
        "Ljava/time/format/DateTimeFormatter;",
        Native::DateFormatter {
            pattern,
            zone: String::new(),
        },
    )
}

/// `parseCaseInsensitive()` — case-insensitive parsing is always on for the
/// text formatters in this shim, so just return the builder for chaining.
fn builder_parse_case_insensitive(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Ljava/time/format/DateTimeFormatterBuilder;", "appendText", "(Ljava/time/temporal/TemporalField;Ljava/util/Map;)Ljava/time/format/DateTimeFormatterBuilder;", true, builder_append_text),
    ne!(
        "Ljava/time/format/DateTimeFormatterBuilder;",
        "<init>",
        "()V",
        true,
        builder_init
    ),
    ne!(
        "Ljava/time/format/DateTimeFormatterBuilder;",
        "appendPattern",
        "(Ljava/lang/String;)Ljava/time/format/DateTimeFormatterBuilder;",
        true,
        builder_append_pattern
    ),
    ne!(
        "Ljava/time/format/DateTimeFormatterBuilder;",
        "parseDefaulting",
        "(Ljava/time/temporal/TemporalField;J)Ljava/time/format/DateTimeFormatterBuilder;",
        true,
        builder_parse_defaulting
    ),
    ne!(
        "Ljava/time/format/DateTimeFormatterBuilder;",
        "parseCaseInsensitive",
        "()Ljava/time/format/DateTimeFormatterBuilder;",
        true,
        builder_parse_case_insensitive
    ),
    ne!(
        "Ljava/time/format/DateTimeFormatterBuilder;",
        "toFormatter",
        "(Ljava/util/Locale;)Ljava/time/format/DateTimeFormatter;",
        true,
        builder_to_formatter
    ),
];
