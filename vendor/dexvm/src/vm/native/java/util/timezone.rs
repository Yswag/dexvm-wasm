//! java.util.TimeZone host shims.

use crate::vm::native::*;

pub(crate) fn time_zone_get_time_zone(vm: &mut Vm, args: &[JValue]) -> R {
    let id = jstr(vm, args[0])?;
    alloc(vm, "Ljava/util/TimeZone;", Native::TimeZone(id))
}

pub(crate) fn time_zone_get_default(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Ljava/util/TimeZone;",
        Native::TimeZone("UTC".to_string()),
    )
}

// wasm:
fn tz_id_of(vm: &Vm, v: JValue) -> Option<String> {
    match payload(vm, v) {
        Some(Native::TimeZone(id)) => Some(id.clone()),
        _ => None,
    }
}

// wasm:
pub(crate) fn time_zone_get_id(vm: &mut Vm, args: &[JValue]) -> R {
    let id = tz_id_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    Ok(new_str(vm, &id))
}

// wasm:
pub(crate) fn time_zone_get_raw_offset(vm: &mut Vm, args: &[JValue]) -> R {
    let id = tz_id_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    Ok(JValue::Int(civil::zone_standard_offset(&id) as i32))
}

/// `getOffset(date)`, daylight saving time included.
fn time_zone_get_offset(vm: &mut Vm, args: &[JValue]) -> R {
    let id = tz_id_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let offset = civil::zone_offset_at(&id, long_of(vm, args[1]));
    Ok(JValue::Int(offset as i32))
}

// wasm:
pub(crate) fn time_zone_to_zone_id(vm: &mut Vm, args: &[JValue]) -> R {
    let id = tz_id_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    alloc(vm, "Ljava/time/ZoneId;", Native::Str(id))
}

/// Native methods for Ljava/util/TimeZone;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Ljava/util/TimeZone;",
        "getTimeZone",
        "(Ljava/lang/String;)Ljava/util/TimeZone;",
        false,
        time_zone_get_time_zone
    ),
    ne!(
        "Ljava/util/TimeZone;",
        "getDefault",
        "()Ljava/util/TimeZone;",
        false,
        time_zone_get_default
    ),
    // wasm:
    ne!(
        "Ljava/util/TimeZone;",
        "getID",
        "()Ljava/lang/String;",
        true,
        time_zone_get_id
    ),
    // wasm:
    ne!(
        "Ljava/util/TimeZone;",
        "getDisplayName",
        "()Ljava/lang/String;",
        true,
        time_zone_get_id
    ),
    // wasm:
    ne!(
        "Ljava/util/TimeZone;",
        "getRawOffset",
        "()I",
        true,
        time_zone_get_raw_offset
    ),
    // wasm:
    ne!(
        "Ljava/util/TimeZone;",
        "getOffset",
        "(J)I",
        true,
        time_zone_get_offset
    ),
    // wasm:
    ne!(
        "Ljava/util/TimeZone;",
        "toZoneId",
        "()Ljava/time/ZoneId;",
        true,
        time_zone_to_zone_id
    ),
];
