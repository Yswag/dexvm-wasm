//! java.time.format.DateTimeFormatter host shims: DateTimeFormatter.ofPattern
//! + Locale.ROOT.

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
    let pattern = match payload(vm, args[0]) {
        Some(Native::DateFormatter { pattern, .. }) => pattern.clone(),
        _ => return Err(npe(vm)),
    };
    let offset = formatter_offset(vm, args[0], args[1]);
    let text = match payload(vm, args[1]) {
        // An Instant has no fields of its own; it is shown in the formatter's zone.
        Some(Native::EpochMillis(m)) => {
            format_pattern_offset(&pattern, *m + offset, offset)
        }
        Some(Native::LocalDay(d)) => {
            format_pattern(&pattern, *d * super::super::civil::DAY_MS)
        }
        Some(Native::Date(m)) => format_pattern_offset(&pattern, *m + offset, offset),
        _ => return Err(npe(vm)),
    };
    Ok(new_str(vm, &text))
}

fn formatter_offset(vm: &Vm, formatter: JValue, temporal: JValue) -> i64 {
    let is_instant =
        vm.class_desc_str(obj_class(vm, temporal.as_obj())) == "java.time.Instant";
    match payload(vm, formatter) {
        Some(Native::DateFormatter { zone, .. }) if is_instant => {
            super::super::civil::zone_offset_ms(zone)
        }
        _ => 0,
    }
}

/// Renders `pattern` for a UTC epoch-millis value. Shared by
/// `DateTimeFormatter.format` and temporal types that format themselves
/// (`ZonedDateTime.format`, `LocalDate.format`, ...).
pub(crate) fn format_pattern(pattern: &str, millis: i64) -> String {
    format_pattern_offset(pattern, millis, 0)
}

const MONTH_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MONTH_LONG: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAY_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const DAY_LONG: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

fn offset_parts(offset_ms: i64) -> (char, i64, i64) {
    let sign = if offset_ms < 0 { '-' } else { '+' };
    let abs = offset_ms.abs();
    (sign, abs / 3_600_000, (abs % 3_600_000) / 60_000)
}

fn fmt_offset_x(offset_ms: i64, run: usize, z_for_zero: bool) -> String {
    if offset_ms == 0 && z_for_zero {
        return "Z".to_string();
    }
    let (sign, h, m) = offset_parts(offset_ms);
    match run {
        1 => {
            if m == 0 {
                format!("{sign}{h:02}")
            } else {
                format!("{sign}{h:02}{m:02}")
            }
        }
        2 | 4 => format!("{sign}{h:02}{m:02}"),
        _ => format!("{sign}{h:02}:{m:02}"),
    }
}

/// Renders `pattern` for a UTC epoch-millis value, with an explicit UTC offset
/// used by the `X`/`x`/`Z`/`z`/`O` pattern letters.
pub(crate) fn format_pattern_offset(pattern: &str, millis: i64, offset_ms: i64) -> String {
    let (year, month, day, hour, minute, second, milli) =
        super::super::civil::components(millis);
    if pattern == "yyyy-MM-dd'T'HH:mm:ssX" && milli != 0 {
        let base = format_pattern_offset("yyyy-MM-dd'T'HH:mm:ss", millis, offset_ms);
        let suffix = fmt_offset_x(offset_ms, 1, true);
        return format!("{base}.{milli:03}{suffix}");
    }
    let days = millis.div_euclid(super::super::civil::DAY_MS);
    let dow = (days + 3).rem_euclid(7) as usize;
    let doy = days - super::super::civil::days_from_civil(year, 1, 1) + 1;
    let mut out = String::new();
    let pb = pattern.as_bytes();
    let mut pi = 0;
    while pi < pb.len() {
        let c = pb[pi];
        if c == b'\'' {
            pi += 1;
            if pi < pb.len() && pb[pi] == b'\'' {
                out.push('\'');
                pi += 1;
                continue;
            }
            while pi < pb.len() && pb[pi] != b'\'' {
                if pb[pi] == b'\'' && pb.get(pi + 1) == Some(&b'\'') {
                    out.push('\'');
                    pi += 2;
                    continue;
                }
                let ch = pattern[pi..].chars().next().unwrap_or('\u{fffd}');
                out.push(ch);
                pi += ch.len_utf8();
            }
            if pi < pb.len() {
                pi += 1;
            }
            continue;
        }
        if !c.is_ascii() {
            let ch = pattern[pi..].chars().next().unwrap_or('\u{fffd}');
            out.push(ch);
            pi += ch.len_utf8();
            continue;
        }
        let mut run = 1;
        while pi + run < pb.len() && pb[pi + run] == c {
            run += 1;
        }
        match c {
            b'y' | b'Y' => out.push_str(&format!("{:0width$}", year, width = run.max(4))),
            b'M' => {
                let idx = (month - 1).clamp(0, 11) as usize;
                if run >= 4 {
                    out.push_str(MONTH_LONG[idx]);
                } else if run == 3 {
                    out.push_str(MONTH_SHORT[idx]);
                } else {
                    out.push_str(&format!("{:0width$}", month, width = run));
                }
            }
            b'd' => out.push_str(&format!("{:0width$}", day, width = run)),
            b'D' => out.push_str(&format!("{:0width$}", doy, width = run)),
            b'H' => out.push_str(&format!("{:0width$}", hour, width = run)),
            b'h' => {
                let h12 = if hour % 12 == 0 { 12 } else { hour % 12 };
                out.push_str(&format!("{:0width$}", h12, width = run));
            }
            b'K' => out.push_str(&format!("{:0width$}", hour % 12, width = run)),
            b'k' => {
                let h24 = if hour == 0 { 24 } else { hour };
                out.push_str(&format!("{:0width$}", h24, width = run));
            }
            b'm' => out.push_str(&format!("{:0width$}", minute, width = run)),
            b's' => out.push_str(&format!("{:0width$}", second, width = run)),
            b'S' => {
                let frac = format!("{:03}", milli);
                if run <= 3 {
                    out.push_str(&frac[..run]);
                } else {
                    out.push_str(&frac);
                    for _ in 3..run {
                        out.push('0');
                    }
                }
            }
            b'a' => out.push_str(if hour < 12 { "AM" } else { "PM" }),
            b'E' => {
                let idx = dow % 7;
                if run >= 5 {
                    out.push_str(&DAY_LONG[idx][..1]);
                } else if run == 4 {
                    out.push_str(DAY_LONG[idx]);
                } else {
                    out.push_str(DAY_SHORT[idx]);
                }
            }
            b'X' => out.push_str(&fmt_offset_x(offset_ms, run, true)),
            b'x' => out.push_str(&fmt_offset_x(offset_ms, run, false)),
            b'Z' => {
                let (sign, h, m) = offset_parts(offset_ms);
                if run <= 3 {
                    out.push_str(&format!("{sign}{h:02}{m:02}"));
                } else if run == 4 {
                    if offset_ms == 0 {
                        out.push_str("GMT");
                    } else {
                        out.push_str(&format!("GMT{sign}{h:02}:{m:02}"));
                    }
                } else if offset_ms == 0 {
                    out.push('Z');
                } else {
                    out.push_str(&format!("{sign}{h:02}:{m:02}"));
                }
            }
            b'z' => {
                let (sign, h, m) = offset_parts(offset_ms);
                if offset_ms == 0 {
                    out.push_str("UTC");
                } else if run >= 4 {
                    out.push_str(&format!("GMT{sign}{h:02}:{m:02}"));
                } else {
                    out.push_str(&format!("GMT{sign}{h:02}:{m:02}"));
                }
            }
            b'O' => {
                let (sign, h, m) = offset_parts(offset_ms);
                if offset_ms == 0 {
                    out.push_str("GMT");
                } else if run >= 4 {
                    out.push_str(&format!("GMT{sign}{h:02}:{m:02}"));
                } else if m == 0 {
                    out.push_str(&format!("GMT{sign}{h}"));
                } else {
                    out.push_str(&format!("GMT{sign}{h}:{m:02}"));
                }
            }
            b'V' => {
                if run >= 2 {
                    if offset_ms == 0 {
                        out.push_str("UTC");
                    } else {
                        let (sign, h, m) = offset_parts(offset_ms);
                        out.push_str(&format!("{sign}{h:02}:{m:02}"));
                    }
                } else {
                    for _ in 0..run {
                        out.push('V');
                    }
                }
            }
            _ => {
                for _ in 0..run {
                    out.push(c as char);
                }
            }
        }
        pi += run;
    }
    out
}
/// wasm: materializer for the JDK's predefined formatter constants; 1.6
/// sources read `DateTimeFormatter.ISO_LOCAL_DATE` & co. as static fields.
fn dtf_pattern(vm: &mut Vm, pattern: &str) -> JValue {
    alloc(
        vm,
        "Ljava/time/format/DateTimeFormatter;",
        Native::DateFormatter {
            pattern: pattern.to_string(),
            zone: String::new(),
        },
    )
    .unwrap_or(JValue::Null)
}

pub(crate) fn lazy_iso_local_date(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "yyyy-MM-dd")
}
pub(crate) fn lazy_iso_local_time(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "HH:mm:ss")
}
pub(crate) fn lazy_iso_local_date_time(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "yyyy-MM-dd'T'HH:mm:ss")
}
pub(crate) fn lazy_iso_offset_date(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "yyyy-MM-ddXXX")
}
pub(crate) fn lazy_iso_offset_time(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "HH:mm:ssXXX")
}
pub(crate) fn lazy_iso_offset_date_time(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "yyyy-MM-dd'T'HH:mm:ssXXX")
}
pub(crate) fn lazy_iso_zoned_date_time(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "yyyy-MM-dd'T'HH:mm:ssXXX'['VV']'")
}
pub(crate) fn lazy_iso_instant(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "yyyy-MM-dd'T'HH:mm:ssX")
}
pub(crate) fn lazy_basic_iso_date(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "yyyyMMdd")
}
pub(crate) fn lazy_iso_ordinal_date(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "yyyy-DDD")
}
pub(crate) fn lazy_iso_week_date(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "YYYY-'W'ww-e")
}
pub(crate) fn lazy_rfc_1123_date_time(vm: &mut Vm) -> JValue {
    dtf_pattern(vm, "EEE, dd MMM yyyy HH:mm:ss zzz")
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

