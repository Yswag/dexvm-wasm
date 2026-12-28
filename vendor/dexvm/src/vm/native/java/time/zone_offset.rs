//! `java.time.ZoneOffset`, tagged with its id like `ZoneId`, and `Year`.

use crate::vm::native::*;

pub(crate) fn utc(vm: &mut Vm) -> JValue {
    let Ok(class) = vm.ensure_class_by_desc("Ljava/time/ZoneOffset;") else {
        return JValue::Null;
    };
    JValue::Obj(vm.arena.alloc(class, Vec::new(), Some(Native::Str("Z".into()))))
}

/// Tagged with its id (`+08:00`), which the zone lookup understands.
fn of_hours(vm: &mut Vm, args: &[JValue]) -> R {
    let hours = int_of(vm, args[0]);
    if hours == 0 {
        return Ok(utc(vm));
    }
    alloc(
        vm,
        "Ljava/time/ZoneOffset;",
        Native::Str(format!("{hours:+03}:00")),
    )
}

fn year_now(vm: &mut Vm, _args: &[JValue]) -> R {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    alloc(
        vm,
        "Ljava/time/Year;",
        Native::IntBox(civil_components(millis).0 as i32),
    )
}

fn year_get_value(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::IntBox(year)) => Ok(JValue::Int(*year)),
        _ => Err(npe(vm)),
    }
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Ljava/time/ZoneOffset;",
        "ofHours",
        "(I)Ljava/time/ZoneOffset;",
        false,
        of_hours
    ),
    ne!(
        "Ljava/time/Year;",
        "now",
        "()Ljava/time/Year;",
        false,
        year_now
    ),
    ne!("Ljava/time/Year;", "getValue", "()I", true, year_get_value),
];
