//! java.time.ZoneId host shim: the zone id string. Offsets come from
//! `civil::zone_offset_ms`, which has no DST rules.

use super::super::civil::zone_offset_ms;
use crate::vm::native::*;

pub(crate) fn zone_of(vm: &mut Vm, args: &[JValue]) -> R {
    let id = jstr(vm, args[0])?;
    alloc(vm, "Ljava/time/ZoneId;", Native::Str(id))
}

pub(crate) fn zone_system_default(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Ljava/time/ZoneId;", Native::Str("Z".into()))
}

/// Offset in millis of a `ZoneId` argument.
pub(super) fn offset_of(vm: &Vm, zone: JValue) -> i64 {
    match payload(vm, zone) {
        Some(Native::Str(id)) => zone_offset_ms(id),
        _ => 0,
    }
}

/// Native methods for Ljava/time/ZoneId;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Ljava/time/ZoneId;",
        "of",
        "(Ljava/lang/String;)Ljava/time/ZoneId;",
        false,
        zone_of
    ),
    ne!(
        "Ljava/time/ZoneId;",
        "systemDefault",
        "()Ljava/time/ZoneId;",
        false,
        zone_system_default
    ),
];
