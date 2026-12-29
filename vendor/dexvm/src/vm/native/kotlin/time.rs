//! Kotlin time value classes and instant helpers.
use crate::vm::native::*;

// wasm: honor actual DurationUnit variants instead of treating every unit as 1000ms.
fn convert_to_millis(vm: &mut Vm, value: i64, unit: JValue) -> Result<i64, NatErr> {
    if unit.is_null_ref() {
        return Ok(value.saturating_mul(1000));
    }
    if let Some(Native::Enum { name, .. }) = payload(vm, unit) {
        return Ok(match name.as_str() {
            "NANOSECONDS" => value / 1_000_000,
            "MICROSECONDS" => value / 1_000,
            "MILLISECONDS" => value,
            "SECONDS" => value.saturating_mul(1_000),
            "MINUTES" => value.saturating_mul(60_000),
            "HOURS" => value.saturating_mul(3_600_000),
            "DAYS" => value.saturating_mul(86_400_000),
            _ => value.saturating_mul(1_000),
        });
    }
    let desc = vm.class_desc_str(obj_class(vm, unit.as_obj()));
    Ok(if desc.starts_with("Lkotlin/time/DurationUnit;") {
        value.saturating_mul(1000)
    } else {
        value
    })
}

pub(super) fn duration_get_zero(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Long(0))
}
pub(super) fn duration_to_duration_int(vm: &mut Vm, args: &[JValue]) -> R {
    let val = int_of(vm, args[0]) as i64;
    Ok(JValue::Long(convert_to_millis(vm, val, args[1])?))
}
pub(super) fn duration_to_duration_long(vm: &mut Vm, args: &[JValue]) -> R {
    let val = long_of(vm, args[0]);
    Ok(JValue::Long(convert_to_millis(vm, val, args[1])?))
}

pub(super) fn kotlin_instant_to_epoch_millis(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::EpochMillis(m)) => Ok(JValue::Long(*m)),
        _ => Err(npe(vm)),
    }
}
/// wasm: materializes `Instant.Companion`; 1.6-era extensions read it as a
/// static field (`sget-object Instant;->Companion`) before calling parse().
pub(crate) fn lazy_instant_companion(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlin/time/Instant$Companion;", Native::Opaque).unwrap_or(JValue::Null)
}

/// wasm: `Instant.Companion.DISTANT_PAST` (year 1, same value as kotlin.time).
pub(super) fn kotlin_instant_distant_past(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlin/time/Instant;",
        Native::EpochMillis(-62_135_596_800_000),
    )
}

/// wasm: `Instant.epochSeconds` (experimental in kotlin.time) as seconds.
pub(super) fn kotlin_instant_epoch_seconds(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::EpochMillis(m)) => Ok(JValue::Long(m.div_euclid(1000))),
        _ => Err(npe(vm)),
    }
}

fn instant_millis(vm: &Vm, value: JValue) -> Option<i64> {
    match payload(vm, value) {
        Some(Native::EpochMillis(m)) => Some(*m),
        _ => None,
    }
}

/// wasm: `Instant.compareTo(other)`.
pub(super) fn kotlin_instant_compare(vm: &mut Vm, args: &[JValue]) -> R {
    let a = instant_millis(vm, args[0]).ok_or_else(|| npe(vm))?;
    let b = instant_millis(vm, args[1]).ok_or_else(|| npe(vm))?;
    Ok(JValue::Int((a - b).signum() as i32))
}

/// wasm: `Instant.minus-UwyO8pc(other)` — the difference as a raw
/// `kotlin.time.Duration` (milliseconds).
pub(super) fn kotlin_instant_minus_instant(vm: &mut Vm, args: &[JValue]) -> R {
    let a = instant_millis(vm, args[0]).ok_or_else(|| npe(vm))?;
    let b = instant_millis(vm, args[1]).ok_or_else(|| npe(vm))?;
    Ok(JValue::Long(a - b))
}

/// ISO-8601 in UTC, as `Instant.toString()` writes it.
pub(crate) fn instant_iso(millis: i64) -> String {
    let (y, mo, d, h, mi, s, ms) = crate::vm::native::civil_components(millis);
    let mut out = format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}");
    if ms != 0 {
        out.push_str(&format!(".{ms:03}"));
    }
    out.push('Z');
    out
}

fn kotlin_instant_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = instant_millis(vm, args[0]).ok_or_else(|| npe(vm))?;
    Ok(new_str(vm, &instant_iso(millis)))
}

// wasm: args[0] is the Companion receiver of both.
fn kotlin_instant_from_epoch_millis(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = long_of(vm, args[1]);
    alloc(vm, "Lkotlin/time/Instant;", Native::EpochMillis(millis))
}
fn kotlin_instant_from_epoch_seconds_default(vm: &mut Vm, args: &[JValue]) -> R {
    let nanos = if int_of(vm, args[3]) & 2 != 0 {
        0
    } else {
        long_of(vm, args[2])
    };
    let millis = long_of(vm, args[1])
        .saturating_mul(1000)
        .saturating_add(nanos.div_euclid(1_000_000));
    alloc(vm, "Lkotlin/time/Instant;", Native::EpochMillis(millis))
}

pub(super) fn kotlin_instant_now(vm: &mut Vm, _args: &[JValue]) -> R {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| iae(vm, "clock before epoch"))?
        .as_millis() as i64;
    alloc(vm, "Lkotlin/time/Instant;", Native::EpochMillis(millis))
}
pub(super) fn kotlin_instant_minus(vm: &mut Vm, args: &[JValue]) -> R {
    let base = match payload(vm, args[0]) {
        Some(Native::EpochMillis(m)) => *m,
        _ => return Err(npe(vm)),
    };
    alloc(
        vm,
        "Lkotlin/time/Instant;",
        Native::EpochMillis(base.saturating_sub(long_of(vm, args[1]))),
    )
}
/// Epoch millis of `2024-01-02T03:04:05[.fraction](Z|+hh[:mm])`.
pub(crate) fn parse_iso_instant(text: &str) -> Option<i64> {
    let (date, time) = text.split_once(['T', 't'])?;
    let number = |part: &str, len: usize| -> Option<i64> {
        (part.len() == len && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse().ok())?
    };
    let mut d = date.rsplitn(3, '-');
    let (day, month, year) = (number(d.next()?, 2)?, number(d.next()?, 2)?, d.next()?);
    let year: i64 = year.parse().ok()?;
    let zone_at = time.find(['Z', 'z', '+', '-'])?;
    let (clock, zone) = time.split_at(zone_at);
    let offset_seconds = if zone.eq_ignore_ascii_case("z") {
        0
    } else {
        let mut parts = zone[1..].split(':');
        let hours = number(parts.next()?, 2)?;
        let minutes = parts.next().map_or(Some(0), |part| number(part, 2))?;
        let seconds = parts.next().map_or(Some(0), |part| number(part, 2))?;
        let total = hours * 3600 + minutes * 60 + seconds;
        if zone.starts_with('-') { -total } else { total }
    };
    let (clock, fraction) = match clock.split_once('.') {
        Some((_, "")) => return None,
        Some((clock, fraction)) => (clock, fraction),
        None => (clock, ""),
    };
    if fraction.len() > 9 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut c = clock.split(':');
    let (hour, minute, second) = (
        number(c.next()?, 2)?,
        number(c.next()?, 2)?,
        number(c.next()?, 2)?,
    );
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let month_days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if c.next().is_some()
        || !(1..=12).contains(&month)
        || day < 1
        || day > month_days[(month - 1) as usize]
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let millis: i64 = format!("{fraction:0<3}")[..3].parse().ok()?;
    let start = crate::vm::native::civil_compose(year as i32, month as i32 - 1, day as i32, 0, 0, 0, 0);
    Some(start + (hour * 3600 + minute * 60 + second - offset_seconds) * 1000 + millis)
}

pub(super) fn kotlin_instant_parse_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[1])?;
    match parse_iso_instant(&text) {
        Some(millis) => alloc(vm, "Lkotlin/time/Instant;", Native::EpochMillis(millis)),
        None => Ok(JValue::Null),
    }
}

fn kotlin_instant_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let instant = kotlin_instant_parse_or_null(vm, args)?;
    if instant.is_null_ref() {
        let text = charseq_of(vm, args[1])?;
        return Err(iae(vm, format!("Failed to parse an instant from '{text}'")));
    }
    Ok(instant)
}

fn keiyoushi_duration_minus(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Long(long_of(vm, args[0]) - long_of(vm, args[1])))
}
fn keiyoushi_duration_compare(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(
        long_of(vm, args[0]).cmp(&long_of(vm, args[1])) as i32
    ))
}
fn keiyoushi_duration_equals(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(
        long_of(vm, args[0]) == long_of(vm, args[1]),
    )))
}
fn duration_plus(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Long(
        long_of(vm, args[0]).saturating_add(long_of(vm, args[1])),
    ))
}
fn duration_is_positive(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(long_of(vm, args[0]) > 0)))
}
fn duration_negate(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Long(long_of(vm, args[0]).saturating_neg()))
}
fn duration_times_int(vm: &mut Vm, args: &[JValue]) -> R {
    let factor = i64::from(int_of(vm, args[1]));
    Ok(JValue::Long(long_of(vm, args[0]).saturating_mul(factor)))
}
fn kotlin_instant_plus(vm: &mut Vm, args: &[JValue]) -> R {
    let base = instant_millis(vm, args[0]).ok_or_else(|| npe(vm))?;
    let millis = base.saturating_add(long_of(vm, args[1]));
    alloc(vm, "Lkotlin/time/Instant;", Native::EpochMillis(millis))
}

// TimeSource.Monotonic: a mark is the reading in milliseconds, the same unit as
// a raw Duration, so mark arithmetic is plain Duration arithmetic.
fn monotonic_millis() -> i64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as i64
}
/// A mark passed raw to the static `-impl` forms or boxed as the receiver.
fn time_mark_of(vm: &Vm, mark: JValue) -> i64 {
    match payload(vm, mark) {
        Some(Native::Duration(raw)) => *raw,
        _ => long_of(vm, mark),
    }
}
fn time_mark_now(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Long(monotonic_millis()))
}
fn time_mark_elapsed(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Long(monotonic_millis() - time_mark_of(vm, args[0])))
}
fn time_mark_has_passed(vm: &mut Vm, args: &[JValue]) -> R {
    let passed = monotonic_millis() >= time_mark_of(vm, args[0]);
    Ok(JValue::Int(i32::from(passed)))
}
fn time_mark_has_not_passed(vm: &mut Vm, args: &[JValue]) -> R {
    let pending = monotonic_millis() < time_mark_of(vm, args[0]);
    Ok(JValue::Int(i32::from(pending)))
}
fn time_mark_box(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;",
        Native::Duration(long_of(vm, args[0])),
    )
}
fn duration_box(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlin/time/Duration;",
        Native::Duration(long_of(vm, args[0])),
    )
}
fn duration_unbox(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Duration(raw)) => Ok(JValue::Long(*raw)),
        _ => Err(npe(vm)),
    }
}
fn duration_nanos_impl(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Long(long_of(vm, args[0]).saturating_mul(1_000_000)))
}
fn duration_millis_impl(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Long(long_of(vm, args[0])))
}
/// Formats the millisecond raw value the way `Duration.toString()` renders
/// multi-unit durations (e.g. "1h 5m 30s", "250ms", "1.5s").
fn format_duration_millis(millis: i64) -> String {
    if millis == 0 {
        return "0s".to_string();
    }
    let neg = millis < 0;
    let mut ms = millis.unsigned_abs();
    let body = if ms < 1000 {
        format!("{ms}ms")
    } else {
        let days = ms / 86_400_000;
        ms %= 86_400_000;
        let hours = ms / 3_600_000;
        ms %= 3_600_000;
        let minutes = ms / 60_000;
        ms %= 60_000;
        let seconds = ms / 1000;
        let sub_ms = ms % 1000;
        let mut parts = Vec::new();
        if days > 0 {
            parts.push(format!("{days}d"));
        }
        if hours > 0 {
            parts.push(format!("{hours}h"));
        }
        if minutes > 0 {
            parts.push(format!("{minutes}m"));
        }
        if seconds > 0 || sub_ms > 0 || parts.is_empty() {
            if sub_ms > 0 {
                let frac = format!("{sub_ms:03}");
                let frac = frac.trim_end_matches('0');
                parts.push(if frac.is_empty() {
                    format!("{seconds}s")
                } else {
                    format!("{seconds}.{frac}s")
                });
            } else {
                parts.push(format!("{seconds}s"));
            }
        }
        parts.join(" ")
    };
    if neg {
        format!("-{body}")
    } else {
        body
    }
}
fn duration_to_string_impl(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = long_of(vm, args[0]);
    Ok(new_str(vm, &format_duration_millis(millis)))
}
fn duration_compare_to(vm: &mut Vm, args: &[JValue]) -> R {
    let a = match payload(vm, args[0]) {
        Some(Native::Duration(raw)) => *raw,
        _ => return Err(npe(vm)),
    };
    let b = match payload(vm, args[1]) {
        Some(Native::Duration(raw)) => *raw,
        _ => long_of(vm, args[1]),
    };
    Ok(JValue::Int(a.cmp(&b) as i32))
}

fn duration_to_duration_double(vm: &mut Vm, args: &[JValue]) -> R {
    // One unit in nanoseconds, then rounded as a Duration keeps it.
    let unit = match payload(vm, args[1]) {
        Some(Native::Enum { name, .. }) => match name.as_str() {
            "NANOSECONDS" => 1.0,
            "MICROSECONDS" => 1e3,
            "MILLISECONDS" => 1e6,
            "MINUTES" => 6e10,
            "HOURS" => 3.6e12,
            "DAYS" => 8.64e13,
            _ => 1e9,
        },
        _ => 1e9,
    };
    let value = double_of(vm, args[0]);
    if value.is_nan() {
        return Err(iae(vm, "Duration value cannot be NaN."));
    }
    Ok(JValue::Long((value * unit / 1e6).round() as i64))
}

fn duration_div_int(vm: &mut Vm, args: &[JValue]) -> R {
    match int_of(vm, args[1]) {
        0 => Err(iae(vm, "Dividing zero duration by zero yields an undefined result.")),
        divisor => Ok(JValue::Long(long_of(vm, args[0]) / i64::from(divisor))),
    }
}

/// `Instant.DISTANT_FUTURE`: +100000-01-01T00:00:00Z less a nanosecond.
fn kotlin_instant_distant_future(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlin/time/Instant;",
        Native::EpochMillis(3_093_527_980_799_999),
    )
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Lkotlin/time/DurationKt;", "toDuration", "(DLkotlin/time/DurationUnit;)J", false, duration_to_duration_double),
    ne!("Lkotlin/time/Duration;", "div-UwyO8pc", "(JI)J", false, duration_div_int),
    ne!("Lkotlin/time/Instant$Companion;", "getDISTANT_FUTURE", "()Lkotlin/time/Instant;", true, kotlin_instant_distant_future),
    ne!("Lkotlin/time/TimeSource$Monotonic;", "markNow-z9LOYto", "()J", true, time_mark_now),
    ne!("Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;", "elapsedNow-UwyO8pc", "(J)J", false, time_mark_elapsed),
    ne!("Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;", "elapsedNow-UwyO8pc", "()J", true, time_mark_elapsed),
    ne!("Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;", "plus-LRDsOJo", "(JJ)J", false, duration_plus),
    ne!("Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;", "minus-6eNON_k", "(JJ)J", false, keiyoushi_duration_minus),
    ne!("Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;", "compareTo-6eNON_k", "(JJ)I", false, keiyoushi_duration_compare),
    ne!("Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;", "hasPassedNow-impl", "(J)Z", false, time_mark_has_passed),
    ne!("Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;", "hasPassedNow", "()Z", true, time_mark_has_passed),
    ne!("Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;", "hasNotPassedNow-impl", "(J)Z", false, time_mark_has_not_passed),
    ne!("Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;", "hasNotPassedNow", "()Z", true, time_mark_has_not_passed),
    ne!("Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;", "box-impl", "(J)Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;", false, time_mark_box),
    ne!("Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;", "unbox-impl", "()J", true, duration_unbox),
    ne!("Lkotlin/time/TimeMark;", "elapsedNow-UwyO8pc", "()J", true, time_mark_elapsed),
    ne!("Lkotlin/time/TimeMark;", "hasNotPassedNow", "()Z", true, time_mark_has_not_passed),
    ne!("Lkotlin/time/Duration;", "isPositive-impl", "(J)Z", false, duration_is_positive),
    ne!("Lkotlin/time/Duration;", "unaryMinus-UwyO8pc", "(J)J", false, duration_negate),
    ne!("Lkotlin/time/Duration;", "times-UwyO8pc", "(JI)J", false, duration_times_int),
    ne!("Lkotlin/time/Instant;", "compareTo", "(Ljava/lang/Object;)I", true, kotlin_instant_compare),
    ne!("Lkotlin/time/Instant;", "plus-LRDsOJo", "(J)Lkotlin/time/Instant;", true, kotlin_instant_plus),
    ne!("Lkotlin/time/Instant$Companion;", "fromEpochMilliseconds", "(J)Lkotlin/time/Instant;", true, kotlin_instant_from_epoch_millis),
    ne!("Lkotlin/time/Instant$Companion;", "fromEpochSeconds$default", "(Lkotlin/time/Instant$Companion;JJILjava/lang/Object;)Lkotlin/time/Instant;", false, kotlin_instant_from_epoch_seconds_default),
    ne!(
        "Lkotlin/time/Duration$Companion;",
        "getZERO-UwyO8pc",
        "()J",
        true,
        duration_get_zero
    ),
    ne!(
        "Lkotlin/time/DurationKt;",
        "toDuration",
        "(ILkotlin/time/DurationUnit;)J",
        false,
        duration_to_duration_int
    ),
    ne!(
        "Lkotlin/time/DurationKt;",
        "toDuration",
        "(JLkotlin/time/DurationUnit;)J",
        false,
        duration_to_duration_long
    ),
    ne!(
        "Lkotlin/time/Instant;",
        "toEpochMilliseconds",
        "()J",
        true,
        kotlin_instant_to_epoch_millis
    ),
    ne!(
        "Lkotlin/time/Instant;",
        "minus-LRDsOJo",
        "(J)Lkotlin/time/Instant;",
        true,
        kotlin_instant_minus
    ),
    ne!(
        "Lkotlin/time/Clock$System;",
        "now",
        "()Lkotlin/time/Instant;",
        true,
        kotlin_instant_now
    ),
    ne!(
        "Lkotlin/time/Instant$Companion;",
        "parseOrNull",
        "(Ljava/lang/CharSequence;)Lkotlin/time/Instant;",
        true,
        kotlin_instant_parse_or_null
    ),
    ne!(
        "Lkotlin/time/Instant$Companion;",
        "parse",
        "(Ljava/lang/CharSequence;)Lkotlin/time/Instant;",
        true,
        kotlin_instant_parse
    ),
    ne!(
        "Lkotlin/time/Instant$Companion;",
        "getDISTANT_PAST",
        "()Lkotlin/time/Instant;",
        true,
        kotlin_instant_distant_past
    ),
    ne!(
        "Lkotlin/time/Instant;",
        "getEpochSeconds",
        "()J",
        true,
        kotlin_instant_epoch_seconds
    ),
    ne!(
        "Lkotlin/time/Instant;",
        "compareTo",
        "(Lkotlin/time/Instant;)I",
        true,
        kotlin_instant_compare
    ),
    ne!(
        "Lkotlin/time/Instant;",
        "minus-UwyO8pc",
        "(Lkotlin/time/Instant;)J",
        true,
        kotlin_instant_minus_instant
    ),
    ne!(
        "Lkotlin/time/Instant;",
        "toString",
        "()Ljava/lang/String;",
        true,
        kotlin_instant_to_string
    ),
    ne!(
        "Lkotlin/time/Duration;",
        "minus-LRDsOJo",
        "(JJ)J",
        false,
        keiyoushi_duration_minus
    ),
    ne!(
        "Lkotlin/time/Duration;",
        "compareTo-LRDsOJo",
        "(JJ)I",
        false,
        keiyoushi_duration_compare
    ),
    ne!(
        "Lkotlin/time/Duration;",
        "equals-impl0",
        "(JJ)Z",
        false,
        keiyoushi_duration_equals
    ),
    ne!(
        "Lkotlin/time/Duration;",
        "box-impl",
        "(J)Lkotlin/time/Duration;",
        false,
        duration_box
    ),
    ne!(
        "Lkotlin/time/Duration;",
        "unbox-impl",
        "()J",
        true,
        duration_unbox
    ),
    ne!(
        "Lkotlin/time/Duration;",
        "getInWholeNanoseconds-impl",
        "(J)J",
        false,
        duration_nanos_impl
    ),
    ne!(
        "Lkotlin/time/Duration;",
        "getInWholeMilliseconds-impl",
        "(J)J",
        false,
        duration_millis_impl
    ),
    ne!(
        "Lkotlin/time/Duration;",
        "compareTo",
        "(Ljava/lang/Object;)I",
        true,
        duration_compare_to
    ),
    ne!(
        "Lkotlin/time/Duration;",
        "toString-impl",
        "(J)Ljava/lang/String;",
        false,
        duration_to_string_impl
    ),
];
