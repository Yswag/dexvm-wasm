//! java.time.ZoneId host shim: the zone id string. Offsets come from the
//! table in `civil`.

use super::super::civil::{zone_offset_ms, zone_standard_offset};
use super::pattern::offset_id;
use crate::vm::native::*;

pub(crate) fn zone_of(vm: &mut Vm, args: &[JValue]) -> R {
    let id = jstr(vm, args[0])?;
    let id = canonical(vm, &id)?;
    alloc(vm, "Ljava/time/ZoneId;", Native::Str(id))
}

/// `GMT+8` is `GMT+08:00` and `+8` is `+08:00`.
fn canonical(vm: &mut Vm, id: &str) -> Result<String, NatErr> {
    let Some(sign) = id.find(['+', '-']).filter(|_| !id.contains('/')) else {
        if !id.starts_with(|c: char| c.is_ascii_alphabetic()) {
            let class = "Ljava/time/DateTimeException;";
            let message = format!("Invalid ID for region-based ZoneId, invalid format: {id}");
            return Err(NatErr::Throw(vm.throwable_of(class, message)));
        }
        return Ok(id.to_string());
    };
    Ok(match offset_id(zone_standard_offset(id)).as_str() {
        "Z" if sign > 0 => id[..sign].to_string(),
        offset => format!("{}{offset}", &id[..sign]),
    })
}

pub(crate) fn zone_system_default(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Ljava/time/ZoneId;", Native::Str("Z".into()))
}

/// The id of a `ZoneId` or `ZoneOffset`.
pub(super) fn id_of(vm: &Vm, zone: JValue) -> String {
    match payload(vm, zone) {
        Some(Native::Str(id)) => id.clone(),
        _ => "Z".to_string(),
    }
}

/// Offset in millis of a `ZoneId` whose clocks show `local`.
pub(super) fn offset_of(vm: &Vm, zone: JValue, local: i64) -> i64 {
    zone_offset_ms(&id_of(vm, zone), local)
}

fn zone_text(vm: &mut Vm, args: &[JValue]) -> R {
    let id = id_of(vm, args[0]);
    Ok(new_str(vm, &id))
}

/// Native methods for Ljava/time/ZoneId;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Ljava/time/ZoneId;", "getId", "()Ljava/lang/String;", true, zone_text),
    ne!("Ljava/time/ZoneId;", "toString", "()Ljava/lang/String;", true, zone_text),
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
