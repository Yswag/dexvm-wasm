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

/// wasm: `Instant.toString()` in ISO-8601 UTC.
pub(super) fn kotlin_instant_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let m = instant_millis(vm, args[0]).ok_or_else(|| npe(vm))?;
    let (y, mo, d, h, mi, s, ms) = crate::vm::native::civil_components(m);
    let mut out = format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}");
    if ms != 0 {
        out.push_str(&format!(".{ms:03}"));
    }
    out.push('Z');
    Ok(new_str(vm, &out))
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
pub(super) fn kotlin_instant_parse_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[1]).unwrap_or_default();
    let Some((date, time)) = text.split_once('T') else {
        return Ok(JValue::Null);
    };
    let mut d = date.split('-');
    let (Ok(y), Ok(m), Ok(day)) = (
        d.next().unwrap_or("").parse::<i64>(),
        d.next().unwrap_or("").parse::<i64>(),
        d.next().unwrap_or("").parse::<i64>(),
    ) else {
        return Ok(JValue::Null);
    };
    let time = time.strip_suffix('Z').unwrap_or(time);
    let (clock, frac) = time.split_once('.').map_or((time, ""), |v| v);
    let mut c = clock.split(':');
    let (Ok(h), Ok(min), Ok(sec)) = (
        c.next().unwrap_or("").parse::<i64>(),
        c.next().unwrap_or("").parse::<i64>(),
        c.next().unwrap_or("").parse::<i64>(),
    ) else {
        return Ok(JValue::Null);
    };
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let month_days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1..=12).contains(&m)
        || day < 1
        || day > month_days[(m - 1) as usize]
        || h > 23
        || min > 59
        || sec > 60
    {
        return Ok(JValue::Null);
    }
    // Howard Hinnant's civil-date conversion, using Euclidean division so
    // dates before the Unix epoch are handled correctly as well.
    let adjusted_year = y - i64::from(m <= 2);
    let era = adjusted_year.div_euclid(400);
    let year_of_era = adjusted_year - era * 400;
    let shifted_month = m + if m > 2 { -3 } else { 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    let fraction_millis = frac
        .bytes()
        .take(3)
        .try_fold((0_i64, 0_u8), |(value, digits), byte| {
            byte.is_ascii_digit()
                .then_some((value * 10 + i64::from(byte - b'0'), digits + 1))
        })
        .map(|(value, digits)| value * 10_i64.pow(u32::from(3 - digits)))
        .unwrap_or(0);
    let millis = (days * 86_400 + h * 3600 + min * 60 + sec) * 1000 + fraction_millis;
    alloc(vm, "Lkotlin/time/Instant;", Native::EpochMillis(millis))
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

pub(crate) const TABLE: &[NativeEntry] = &[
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
        kotlin_instant_parse_or_null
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
