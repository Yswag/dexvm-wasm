//! java.text.SimpleDateFormat host shims.

use crate::vm::native::*;

// TimeZone helpers (moved from java/text timezone.rs section).

pub(crate) fn date_format_set_time_zone(vm: &mut Vm, args: &[JValue]) -> R {
    let zone = match payload(vm, args[1]) {
        Some(Native::TimeZone(z)) => z.clone(),
        _ => "UTC".to_string(),
    };
    let Some(Native::DateFormatter { zone: dst, .. }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    *dst = zone;
    Ok(JValue::Null)
}

pub(crate) fn simple_date_format_init(vm: &mut Vm, args: &[JValue]) -> R {
    let pat = jstr(vm, args[1])?;
    let Some(Native::DateFormatter { pattern, .. }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    *pattern = pat;
    Ok(JValue::Null)
}

pub(crate) fn simple_date_format_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern = match payload(vm, args[0]) {
        Some(Native::DateFormatter { pattern, .. }) => pattern.clone(),
        _ => return Err(npe(vm)),
    };
    Ok(new_str(vm, &pattern))
}

/// Minimal `parse(String, ParsePosition)` for `yyyy-MM-dd HH:mm`-style
/// patterns: supports `y M d H m s` (1-4 digits), quoted literals, and
/// literal punctuation. On success the ParsePosition index advances past
/// the parsed text; on failure it is left unchanged and null is returned.
pub(crate) fn simple_date_format_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[1])?;
    let (pattern, zone) = match payload(vm, args[0]) {
        Some(Native::DateFormatter { pattern, zone }) => (pattern.clone(), zone.clone()),
        _ => return Err(npe(vm)),
    };
    let start = match args.get(2).and_then(|v| payload(vm, *v)) {
        Some(Native::ParsePosition(i)) => (*i).max(0) as usize,
        _ => 0,
    };
    let bytes = text.as_bytes();
    let mut pos = start;
    let mut y: i64 = 1970;
    let mut mo: i64 = 1;
    let mut d: i64 = 1;
    let mut h: i64 = 0;
    let mut mi: i64 = 0;
    let mut s: i64 = 0;
    let mut frac: i64 = 0;
    let mut tz_min: i64 = 0;
    let mut tz_seen = false;
    let mut ok = true;
    let mut seen_any = false;
    let mut pi = 0;
    while pi < pattern.len() {
        let c = pattern.as_bytes()[pi];
        let mut run = 1;
        while pi + run < pattern.len() && pattern.as_bytes()[pi + run] == c {
            run += 1;
        }
        if c == b'\'' {
            pi += 1;
            while pi < pattern.len() && pattern.as_bytes()[pi] != b'\'' {
                if pos < bytes.len() && bytes[pos] == pattern.as_bytes()[pi] {
                    pos += 1;
                } else {
                    ok = false;
                }
                pi += 1;
            }
            pi += 1;
            continue;
        }
        if !c.is_ascii_alphabetic() {
            if pos < bytes.len() && (bytes[pos] == c || (c == b' ' && bytes[pos] == b' ')) {
                pos += 1;
            } else {
                ok = false;
            }
            pi += run;
            continue;
        }
        match c {
            b'y' | b'Y' => {
                if let Some(v) = read_int(bytes, &mut pos) {
                    y = if run <= 2 && v < 100 {
                        if v < 70 { 2000 + v as i64 } else { 1900 + v as i64 }
                    } else {
                        v as i64
                    };
                    seen_any = true;
                } else {
                    ok = false;
                }
            }
            b'M' => {
                if run >= 3 {
                    let rest = std::str::from_utf8(&bytes[pos..]).unwrap_or("");
                    let name: String = rest.chars().take_while(|c| c.is_alphabetic()).take(9).collect();
                    let lower = name.to_lowercase();
                    let months = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
                    if let Some(i) = months.iter().position(|m| m.starts_with(&lower[..lower.len().min(3)]) && !lower.is_empty()) {
                        mo = i as i64 + 1;
                        pos += name.len();
                        seen_any = true;
                    } else {
                        ok = false;
                    }
                } else if let Some(v) = read_int(bytes, &mut pos) {
                    mo = v as i64;
                    seen_any = true;
                } else {
                    ok = false;
                }
            }
            b'd' => {
                if let Some(v) = read_int(bytes, &mut pos) {
                    d = v as i64;
                    seen_any = true;
                } else {
                    ok = false;
                }
            }
            b'H' => {
                if let Some(v) = read_int(bytes, &mut pos) {
                    h = v as i64;
                    seen_any = true;
                } else {
                    ok = false;
                }
            }
            b'm' => {
                if let Some(v) = read_int(bytes, &mut pos) {
                    mi = v as i64;
                    seen_any = true;
                } else {
                    ok = false;
                }
            }
            b's' => {
                if let Some(v) = read_int(bytes, &mut pos) {
                    s = v as i64;
                    seen_any = true;
                } else {
                    ok = false;
                }
            }
            b'S' => {
                let start = pos;
                while pos < bytes.len() && bytes[pos].is_ascii_digit() && pos - start < run {
                    pos += 1;
                }
                if pos == start {
                    ok = false;
                } else {
                    let digits = std::str::from_utf8(&bytes[start..pos]).unwrap_or("0");
                    let padded = format!("{digits:0<3}");
                    frac = padded[..3].parse::<i64>().unwrap_or(0);
                    seen_any = true;
                }
            }
            b'Z' | b'z' | b'X' | b'x' => {
                let start = pos;
                if pos < bytes.len() && (bytes[pos] == b'+' || bytes[pos] == b'-') {
                    let sign = if bytes[pos] == b'-' { -1 } else { 1 };
                    pos += 1;
                    let h_start = pos;
                    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                        pos += 1;
                    }
                    let hh: i64 = std::str::from_utf8(&bytes[h_start..pos]).unwrap_or("0").parse().unwrap_or(0);
                    if pos < bytes.len() && bytes[pos] == b':' {
                        pos += 1;
                    }
                    let m_start = pos;
                    while pos < bytes.len() && bytes[pos].is_ascii_digit() && pos - m_start < 2 {
                        pos += 1;
                    }
                    let mm: i64 = std::str::from_utf8(&bytes[m_start..pos]).unwrap_or("0").parse().unwrap_or(0);
                    tz_min = sign * (hh * 60 + mm);
                    tz_seen = true;
                } else if pos < bytes.len() && (bytes[pos] == b'Z' || bytes[pos] == b'z') {
                    pos += 1;
                    tz_min = 0;
                    tz_seen = true;
                } else if pos == start {
                    ok = false;
                }
            }
            _ => pi += run,
        }
        if !ok {
            break;
        }
        pi += run;
    }
    if !ok || !seen_any {
        return Ok(JValue::Null);
    }
    if let Some(Native::ParsePosition(dst)) = args.get(2).and_then(|v| payload_mut(vm, *v)) {
        *dst = pos as i32;
    }
    let days = days_from_civil(y, mo, d);
    let mut ms = days * 86_400_000 + h * 3_600_000 + mi * 60_000 + s * 1000 + frac;
    ms -= if tz_seen { tz_min * 60_000 } else { super::super::civil::zone_offset_ms(&zone) };
    alloc(vm, "Ljava/util/Date;", Native::Date(ms))
}

fn read_int(bytes: &[u8], pos: &mut usize) -> Option<i32> {
    let start = *pos;
    while *pos < bytes.len() && bytes[*pos].is_ascii_digit() && *pos - start < 4 {
        *pos += 1;
    }
    if *pos == start {
        return None;
    }
    let s = std::str::from_utf8(&bytes[start..*pos]).ok()?;
    s.parse().ok()
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's
/// algorithm, inverse of civil_from_days).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Native methods for Ljava/text/SimpleDateFormat;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Ljava/text/SimpleDateFormat;",
        "<init>",
        "(Ljava/lang/String;Ljava/util/Locale;)V",
        true,
        simple_date_format_init
    ),
    ne!(
        "Ljava/text/SimpleDateFormat;",
        "<init>",
        "(Ljava/lang/String;)V",
        true,
        simple_date_format_init
    ),
    ne!(
        "Ljava/text/SimpleDateFormat;",
        "parse",
        "(Ljava/lang/String;Ljava/text/ParsePosition;)Ljava/util/Date;",
        true,
        simple_date_format_parse
    ),
    ne!(
        "Ljava/text/SimpleDateFormat;",
        "parse",
        "(Ljava/lang/String;)Ljava/util/Date;",
        true,
        simple_date_format_parse
    ),
    ne!(
        "Ljava/text/SimpleDateFormat;",
        "toString",
        "()Ljava/lang/String;",
        true,
        simple_date_format_to_string
    ),
];
