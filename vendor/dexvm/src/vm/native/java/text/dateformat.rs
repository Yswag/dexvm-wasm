//! java.text.DateFormat host shims.

use crate::vm::native::*;

pub(crate) fn format_object(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[1]).unwrap_or_default();
    Ok(new_str(vm, &value))
}

pub(crate) fn date_format_set_lenient(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

/// `DateFormat.format(Date)`.
pub(crate) fn date_format_format_date(vm: &mut Vm, args: &[JValue]) -> R {
    let (pattern, zone) = match payload(vm, args[0]) {
        Some(Native::DateFormatter { pattern, zone }) => (pattern.clone(), zone.clone()),
        _ => return Err(npe(vm)),
    };
    let utc = match payload(vm, args[1]) {
        Some(Native::Date(m) | Native::EpochMillis(m)) => *m,
        _ => return Err(npe(vm)),
    };
    let offset = super::super::civil::zone_offset_at(&zone, utc);
    let text = super::super::r#time::pattern::format(&pattern, utc + offset, offset, "");
    Ok(new_str(vm, &text))
}

// DateFormat shares the date_format_* impls with SimpleDateFormat (see simpledateformat.rs).

/// Native methods for Ljava/text/DateFormat;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Ljava/text/DateFormat;",
        "setTimeZone",
        "(Ljava/util/TimeZone;)V",
        true,
        date_format_set_time_zone
    ),
    ne!(
        "Ljava/text/DateFormat;",
        "parse",
        "(Ljava/lang/String;)Ljava/util/Date;",
        true,
        simple_date_format_parse
    ),
    ne!(
        "Ljava/text/Format;",
        "format",
        "(Ljava/lang/Object;)Ljava/lang/String;",
        true,
        format_object
    ),
    ne!(
        "Ljava/text/DateFormat;",
        "format",
        "(Ljava/util/Date;)Ljava/lang/String;",
        true,
        date_format_format_date
    ),
    ne!(
        "Ljava/text/DateFormat;",
        "setLenient",
        "(Z)V",
        true,
        date_format_set_lenient
    ),
];
