//! java.time.Instant host shim: Instant.toEpochMilli on the millis payload
//! produced by the LocalDate.atStartOfDay chain.

use crate::vm::native::*;

pub(crate) fn instant_to_epoch_milli(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::EpochMillis(m)) => Ok(JValue::Long(*m)),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn instant_at_zone(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = instant_millis(vm, args[0])?;
    super::zoned_date_time::zoned_alloc(vm, "Ljava/time/ZonedDateTime;", millis, args[1])
}

pub(crate) fn instant_of_epoch_milli(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Ljava/time/Instant;",
        Native::EpochMillis(long_of(vm, args[0])),
    )
}

pub(crate) fn instant_of_epoch_second(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Ljava/time/Instant;",
        Native::EpochMillis(long_of(vm, args[0]).saturating_mul(1000)),
    )
}

pub(crate) fn instant_of_epoch_second_nano(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = long_of(vm, args[0])
        .saturating_mul(1000)
        .saturating_add(long_of(vm, args[1]) / 1_000_000);
    alloc(vm, "Ljava/time/Instant;", Native::EpochMillis(millis))
}

pub(crate) fn instant_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    match parse_iso_instant(&text) {
        Some(millis) => alloc(vm, "Ljava/time/Instant;", Native::EpochMillis(millis)),
        None => Err(super::date_time_formatter::parse_error(vm, &text)),
    }
}

fn instant_now(vm: &mut Vm, _args: &[JValue]) -> R {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    alloc(vm, "Ljava/time/Instant;", Native::EpochMillis(millis))
}

fn instant_millis(vm: &mut Vm, instant: JValue) -> Result<i64, NatErr> {
    match payload(vm, instant) {
        Some(Native::EpochMillis(m)) => Ok(*m),
        _ => Err(npe(vm)),
    }
}

fn instant_plus_millis(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = instant_millis(vm, args[0])?.saturating_add(long_of(vm, args[1]));
    alloc(vm, "Ljava/time/Instant;", Native::EpochMillis(millis))
}

fn instant_get_epoch_second(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Long(instant_millis(vm, args[0])?.div_euclid(1000)))
}

/// Native methods for Ljava/time/Instant;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Ljava/time/Instant;", "plusMillis", "(J)Ljava/time/Instant;", true, instant_plus_millis),
    ne!("Ljava/time/Instant;", "getEpochSecond", "()J", true, instant_get_epoch_second),
    ne!(
        "Ljava/time/Instant;",
        "now",
        "()Ljava/time/Instant;",
        false,
        instant_now
    ),
    ne!(
        "Ljava/time/Instant;",
        "toEpochMilli",
        "()J",
        true,
        instant_to_epoch_milli
    ),
    ne!(
        "Ljava/time/Instant;",
        "atZone",
        "(Ljava/time/ZoneId;)Ljava/time/ZonedDateTime;",
        true,
        instant_at_zone
    ),
    ne!(
        "Ljava/time/Instant;",
        "ofEpochMilli",
        "(J)Ljava/time/Instant;",
        false,
        instant_of_epoch_milli
    ),
    ne!(
        "Ljava/time/Instant;",
        "ofEpochSecond",
        "(J)Ljava/time/Instant;",
        false,
        instant_of_epoch_second
    ),
    ne!(
        "Ljava/time/Instant;",
        "ofEpochSecond",
        "(JJ)Ljava/time/Instant;",
        false,
        instant_of_epoch_second_nano
    ),
    ne!(
        "Ljava/time/Instant;",
        "parse",
        "(Ljava/lang/CharSequence;)Ljava/time/Instant;",
        false,
        instant_parse
    ),
];
