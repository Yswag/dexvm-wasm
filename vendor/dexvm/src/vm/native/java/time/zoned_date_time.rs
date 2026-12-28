//! java.time.ZonedDateTime / java.time.chrono.ChronoZonedDateTime /
//! java.time.OffsetDateTime host shims. All three are represented the same
//! way as a UTC `Native::EpochMillis` payload (no real timezone/offset or
//! DST tracking, consistent with the rest of `java.time`), so the same
//! arithmetic helpers back every registered class.

use super::super::civil::{
    civil_from_days, components, compose, days_from_civil, zone_offset_ms, DAY_MS,
};
use crate::vm::native::*;

const MONTH_SHORT_NAMES: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const MONTH_LONG_NAMES: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
const DAY_SHORT_NAMES: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const DAY_LONG_NAMES: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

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
    let millis = millis_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let days = millis.div_euclid(DAY_MS);
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days))
}

// wasm: ZonedDateTime / OffsetDateTime -> LocalDateTime
pub(crate) fn zdt_to_local_date_time(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = millis_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    alloc(vm, "Ljava/time/LocalDateTime;", Native::EpochMillis(millis))
}

pub(crate) fn zdt_now_zoned(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Ljava/time/ZonedDateTime;",
        Native::EpochMillis(now_millis()),
    )
}

pub(crate) fn zdt_now_offset(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Ljava/time/OffsetDateTime;",
        Native::EpochMillis(now_millis()),
    )
}

pub(crate) fn zdt_get_year(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = millis_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    Ok(JValue::Int(components(millis).0))
}

fn delta(vm: &mut Vm, args: &[JValue], unit_ms: i64) -> R {
    let millis = millis_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let amount = long_of(vm, args[1]);
    let class = class_desc_of(vm, args[0]);
    alloc(vm, &class, Native::EpochMillis(millis + amount * unit_ms))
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

fn delta_field(vm: &mut Vm, args: &[JValue], sign: i64, field: FieldUnit) -> R {
    let millis = millis_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let amount = sign * long_of(vm, args[1]);
    let class = class_desc_of(vm, args[0]);
    let (year, month, day, hour, minute, second, milli) = components(millis);
    let base_months = year as i64 * 12 + (month - 1) as i64;
    let updated = match field {
        FieldUnit::Months => compose_year_month(
            base_months + amount,
            day,
            hour,
            minute,
            second,
            milli,
        ),
        FieldUnit::Years => compose_year_month(
            base_months + amount * 12,
            day,
            hour,
            minute,
            second,
            milli,
        ),
    };
    alloc(vm, &class, Native::EpochMillis(updated))
}

enum FieldUnit {
    Months,
    Years,
}

pub(crate) fn zdt_plus_days(vm: &mut Vm, args: &[JValue]) -> R {
    delta(vm, args, DAY_MS)
}
pub(crate) fn zdt_minus_days(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = millis_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let amount = long_of(vm, args[1]);
    let class = class_desc_of(vm, args[0]);
    alloc(vm, &class, Native::EpochMillis(millis - amount * DAY_MS))
}
pub(crate) fn zdt_minus_hours(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = millis_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let amount = long_of(vm, args[1]);
    let class = class_desc_of(vm, args[0]);
    alloc(vm, &class, Native::EpochMillis(millis - amount * 3_600_000))
}
pub(crate) fn zdt_minus_minutes(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = millis_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let amount = long_of(vm, args[1]);
    let class = class_desc_of(vm, args[0]);
    alloc(vm, &class, Native::EpochMillis(millis - amount * 60_000))
}
pub(crate) fn zdt_minus_seconds(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = millis_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let amount = long_of(vm, args[1]);
    let class = class_desc_of(vm, args[0]);
    alloc(vm, &class, Native::EpochMillis(millis - amount * 1_000))
}
pub(crate) fn zdt_minus_weeks(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = millis_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let amount = long_of(vm, args[1]);
    let class = class_desc_of(vm, args[0]);
    alloc(
        vm,
        &class,
        Native::EpochMillis(millis - amount * 7 * DAY_MS),
    )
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
    let millis = millis_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let unit = match payload(vm, args[1]) {
        Some(Native::Str(s)) => s.clone(),
        _ => "DAYS".to_string(),
    };
    let class = class_desc_of(vm, args[0]);
    let truncated = match unit.as_str() {
        "DAYS" => millis.div_euclid(DAY_MS) * DAY_MS,
        "HOURS" => millis.div_euclid(3_600_000) * 3_600_000,
        "MINUTES" => millis.div_euclid(60_000) * 60_000,
        "SECONDS" => millis.div_euclid(1_000) * 1_000,
        _ => millis,
    };
    alloc(vm, &class, Native::EpochMillis(truncated))
}

/// `ZonedDateTime.parse(text, formatter)` for `y M d H m s`-style patterns
/// (mirrors `SimpleDateFormat.parse`'s pattern-letter subset).
pub(crate) fn zdt_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let pattern = match payload(vm, args[1]) {
        Some(Native::DateFormatter { pattern, .. }) => pattern.clone(),
        _ => "yyyy-MM-dd'T'HH:mm:ss".to_string(),
    };
    let millis = parse_pattern_millis(&text, &pattern)
        .ok_or_else(|| NatErr::Throw(vm.err_iae(format!("unparseable date: {text}"))))?;
    alloc(vm, "Ljava/time/ZonedDateTime;", Native::EpochMillis(millis))
}

fn read_digits_at(bytes: &[u8], pos: &mut usize, max: usize, allow_sign: bool) -> Option<i64> {
    let start = *pos;
    let mut negative = false;
    if allow_sign && *pos < bytes.len() && (bytes[*pos] == b'-' || bytes[*pos] == b'+') {
        negative = bytes[*pos] == b'-';
        *pos += 1;
    }
    let digit_start = *pos;
    while *pos < bytes.len() && bytes[*pos].is_ascii_digit() && *pos - digit_start < max {
        *pos += 1;
    }
    if *pos == digit_start {
        *pos = start;
        return None;
    }
    let value: i64 = std::str::from_utf8(&bytes[digit_start..*pos])
        .ok()?
        .parse()
        .ok()?;
    Some(if negative { -value } else { value })
}

fn parse_offset_at(bytes: &[u8], pos: &mut usize) -> Option<i64> {
    if *pos >= bytes.len() {
        return None;
    }
    if bytes[*pos] == b'Z' || bytes[*pos] == b'z' {
        *pos += 1;
        return Some(0);
    }
    let sign = match bytes[*pos] {
        b'+' => 1i64,
        b'-' => -1i64,
        _ => return None,
    };
    *pos += 1;
    let hours = read_digits_at(bytes, pos, 2, false)?;
    let mut minutes = 0i64;
    if *pos < bytes.len() && bytes[*pos] == b':' {
        *pos += 1;
        minutes = read_digits_at(bytes, pos, 2, false)?;
    } else if *pos + 1 < bytes.len()
        && bytes[*pos].is_ascii_digit()
        && bytes[*pos + 1].is_ascii_digit()
    {
        minutes = read_digits_at(bytes, pos, 2, false)?;
    }
    Some(sign * (hours * 3_600_000 + minutes * 60_000))
}

fn parse_zone_name_at(bytes: &[u8], pos: &mut usize) -> Option<i64> {
    if *pos < bytes.len() && (bytes[*pos] == b'Z' || bytes[*pos] == b'z') {
        *pos += 1;
        return Some(0);
    }
    for prefix in [b"GMT".as_slice(), b"UTC".as_slice()] {
        if bytes.len() >= *pos + prefix.len()
            && bytes[*pos..*pos + prefix.len()].eq_ignore_ascii_case(prefix)
        {
            *pos += prefix.len();
            if *pos >= bytes.len() {
                return Some(0);
            }
            if bytes[*pos] == b'+' || bytes[*pos] == b'-' {
                return parse_offset_at(bytes, pos);
            }
            // GMT0 / GMT+8 style single-digit hours
            if bytes[*pos].is_ascii_digit() {
                let hours = read_digits_at(bytes, pos, 2, false)?;
                return Some(hours * 3_600_000);
            }
            if bytes[*pos] == b':' {
                *pos += 1;
                let hours = read_digits_at(bytes, pos, 2, false)?;
                return Some(hours * 3_600_000);
            }
            return Some(0);
        }
    }
    if *pos < bytes.len() && (bytes[*pos] == b'+' || bytes[*pos] == b'-') {
        return parse_offset_at(bytes, pos);
    }
    None
}

fn match_name_at(bytes: &[u8], pos: usize, names: &[&str]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for (idx, name) in names.iter().enumerate() {
        let len = name.len();
        if bytes.len() >= pos + len
            && bytes[pos..pos + len].eq_ignore_ascii_case(name.as_bytes())
            && best.map_or(true, |(bl, _)| len > bl)
        {
            best = Some((len, idx));
        }
    }
    best
}

/// Shared by `LocalDateTime.parse` too.
pub(crate) fn parse_pattern_millis(text: &str, pattern: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    let (mut y, mut mo, mut d, mut h, mut mi, mut s) = (1970i64, 1i64, 1i64, 0i64, 0i64, 0i64);
    let mut milli = 0i64;
    let mut offset_ms: Option<i64> = None;
    let mut pm: Option<bool> = None;
    let mut hour12: Option<(i64, bool)> = None;
    let mut day_of_year: Option<i64> = None;
    let mut seen = false;
    let pb = pattern.as_bytes();
    let mut pi = 0usize;
    while pi < pb.len() {
        let c = pb[pi];
        if c == b'\'' {
            pi += 1;
            if pi < pb.len() && pb[pi] == b'\'' {
                if pos >= bytes.len() || bytes[pos] != b'\'' {
                    return None;
                }
                pos += 1;
                pi += 1;
                continue;
            }
            while pi < pb.len() && pb[pi] != b'\'' {
                let ch = pattern[pi..].chars().next()?;
                let len = ch.len_utf8();
                let mut buf = [0u8; 4];
                let literal = ch.encode_utf8(&mut buf).as_bytes();
                if bytes.get(pos..pos + len)? != literal {
                    return None;
                }
                pos += len;
                pi += len;
            }
            if pi >= pb.len() {
                return None;
            }
            pi += 1;
            continue;
        }
        if !c.is_ascii() {
            let ch = pattern[pi..].chars().next()?;
            let len = ch.len_utf8();
            let mut buf = [0u8; 4];
            let literal = ch.encode_utf8(&mut buf).as_bytes();
            if bytes.get(pos..pos + len)? != literal {
                return None;
            }
            pos += len;
            pi += len;
            continue;
        }
        let mut run = 1;
        while pi + run < pb.len() && pb[pi + run] == c {
            run += 1;
        }
        if !c.is_ascii_alphabetic() {
            for _ in 0..run {
                if pos >= bytes.len() || bytes[pos] != c {
                    return None;
                }
                pos += 1;
            }
            pi += run;
            continue;
        }
        // Fields without a separator ("yyyyMMdd") are as wide as their pattern.
        let adjacent = pb.get(pi + run).is_some_and(u8::is_ascii_alphabetic);
        let width = if adjacent {
            run
        } else if c == b'y' {
            run.max(4)
        } else {
            4
        };
        match c {
            b'y' | b'Y' => {
                y = read_digits_at(bytes, &mut pos, width, true)?;
                seen = true;
            }
            b'M' => {
                if run >= 3 {
                    let names: &[&str] = if run == 3 {
                        &MONTH_SHORT_NAMES
                    } else {
                        &MONTH_LONG_NAMES
                    };
                    let (len, idx) = match_name_at(bytes, pos, names)?;
                    pos += len;
                    mo = idx as i64 + 1;
                } else {
                    mo = read_digits_at(bytes, &mut pos, width, false)?;
                }
                seen = true;
            }
            b'd' => {
                d = read_digits_at(bytes, &mut pos, width, false)?;
                seen = true;
            }
            b'D' => {
                day_of_year = Some(read_digits_at(bytes, &mut pos, width, false)?);
                seen = true;
            }
            b'H' => {
                h = read_digits_at(bytes, &mut pos, width, false)?;
                seen = true;
            }
            b'h' => {
                hour12 = Some((read_digits_at(bytes, &mut pos, width, false)?, false));
                seen = true;
            }
            b'K' => {
                hour12 = Some((read_digits_at(bytes, &mut pos, width, false)?, true));
                seen = true;
            }
            b'k' => {
                let v = read_digits_at(bytes, &mut pos, width, false)?;
                h = if v == 24 { 0 } else { v };
                seen = true;
            }
            b'm' => {
                mi = read_digits_at(bytes, &mut pos, width, false)?;
                seen = true;
            }
            b's' => {
                s = read_digits_at(bytes, &mut pos, width, false)?;
                seen = true;
            }
            b'S' => {
                let start = pos;
                while pos < bytes.len() && bytes[pos].is_ascii_digit() && pos - start < run {
                    pos += 1;
                }
                if pos == start {
                    return None;
                }
                let digits = &bytes[start..pos];
                let mut frac = 0i64;
                for i in 0..3 {
                    let digit = digits.get(i).map_or(0, |b| i64::from(*b - b'0'));
                    frac = frac * 10 + digit;
                }
                milli = frac;
                seen = true;
            }
            b'a' => {
                if bytes.len() < pos + 2 {
                    return None;
                }
                let unit = &bytes[pos..pos + 2];
                if unit.eq_ignore_ascii_case(b"AM") {
                    pm = Some(false);
                } else if unit.eq_ignore_ascii_case(b"PM") {
                    pm = Some(true);
                } else {
                    return None;
                }
                pos += 2;
                seen = true;
            }
            b'E' => {
                let (len, _) = if run >= 4 {
                    match_name_at(bytes, pos, &DAY_LONG_NAMES)?
                } else {
                    match_name_at(bytes, pos, &DAY_SHORT_NAMES)?
                };
                pos += len;
                seen = true;
            }
            b'X' | b'x' => {
                offset_ms = Some(parse_offset_at(bytes, &mut pos)?);
                seen = true;
            }
            b'Z' | b'z' | b'O' => {
                offset_ms = Some(parse_zone_name_at(bytes, &mut pos)?);
                seen = true;
            }
            b'V' => {
                if run >= 2 {
                    let start = pos;
                    while pos < bytes.len()
                        && (bytes[pos].is_ascii_alphanumeric()
                            || matches!(bytes[pos], b'/' | b'_' | b'+' | b'-' | b':' | b'.'))
                    {
                        pos += 1;
                    }
                    if pos == start {
                        return None;
                    }
                    let zone = std::str::from_utf8(&bytes[start..pos]).ok()?;
                    offset_ms = Some(zone_offset_ms(zone));
                    seen = true;
                } else {
                    pi += run;
                    continue;
                }
            }
            b'w' | b'e' | b'u' => {
                let _ = read_digits_at(bytes, &mut pos, width, false)?;
                seen = true;
            }
            _ => {}
        }
        pi += run;
    }
    // Accept a trailing instant-style fraction / offset when the pattern did
    // not include zone or fraction letters (e.g. Instant.parse's internal
    // `yyyy-MM-dd'T'HH:mm:ss` pattern).
    if pos < bytes.len() {
        let mut p = pos;
        if bytes[p] == b'.' {
            p += 1;
            let start = p;
            while p < bytes.len() && bytes[p].is_ascii_digit() {
                p += 1;
            }
            if p == start {
                return None;
            }
            if milli == 0 {
                let digits = &bytes[start..p];
                let mut frac = 0i64;
                for i in 0..3 {
                    let digit = digits.get(i).map_or(0, |b| i64::from(*b - b'0'));
                    frac = frac * 10 + digit;
                }
                milli = frac;
            }
        }
        if p < bytes.len() {
            if offset_ms.is_some() {
                return None;
            }
            let extra = parse_zone_name_at(bytes, &mut p)?;
            offset_ms = Some(extra);
        }
        if p != bytes.len() {
            return None;
        }
    }
    if !seen {
        return None;
    }
    if let Some(doy) = day_of_year {
        let jan1 = days_from_civil(y as i32, 1, 1);
        let (yy, mm, dd) = civil_from_days(jan1 + doy - 1);
        y = i64::from(yy);
        mo = i64::from(mm);
        d = i64::from(dd);
    }
    if let Some((v, is_k)) = hour12 {
        let is_pm = pm.unwrap_or(false);
        let base = if is_k { v } else { v % 12 };
        h = base + if is_pm { 12 } else { 0 };
    } else if let Some(is_pm) = pm {
        if is_pm && h < 12 {
            h += 12;
        } else if !is_pm && h == 12 {
            h = 0;
        }
    }
    let local = compose(
        y as i32,
        mo as i32 - 1,
        d as i32,
        h as i32,
        mi as i32,
        s as i32,
        milli as i32,
    );
    Some(local - offset_ms.unwrap_or(0))
}

/// `ZonedDateTime.format(formatter)` / `LocalDateTime.format` /
/// `LocalDate.format` — shares the DateTimeFormatter pattern renderer.
fn temporal_format(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern = match payload(vm, args[1]) {
        Some(Native::DateFormatter { pattern, .. }) => pattern.clone(),
        _ => return Err(npe(vm)),
    };
    let millis = match payload(vm, args[0]) {
        Some(Native::EpochMillis(m)) => *m,
        Some(Native::LocalDay(d)) => *d * super::super::civil::DAY_MS,
        Some(Native::Date(m)) => *m,
        _ => return Err(npe(vm)),
    };
    Ok(new_str(
        vm,
        &super::date_time_formatter::format_pattern(&pattern, millis),
    ))
}

/// Native methods for Ljava/time/chrono/ChronoZonedDateTime;,
/// Ljava/time/ZonedDateTime; and Ljava/time/OffsetDateTime; (all share the
/// same UTC-epoch-millis representation).
pub(crate) const TABLE: &[NativeEntry] = &[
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
