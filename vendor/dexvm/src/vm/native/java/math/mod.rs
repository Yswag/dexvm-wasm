//! java.math host shims.

mod bigdecimal;
mod biginteger;

pub(crate) use biginteger::{
    lazy_bigint_one, lazy_bigint_ten, lazy_bigint_two, lazy_bigint_zero,
};

use crate::vm::native::*;

/// wasm: materializer for the `RoundingMode` enum constants; the object is
/// opaque because every RoundingMode-taking native ignores the mode.
pub(crate) fn lazy_rounding_mode(vm: &mut Vm) -> JValue {
    alloc(vm, "Ljava/math/RoundingMode;", Native::Opaque).unwrap_or(JValue::Null)
}

fn rounding_mode(vm: &mut Vm, name: &str, ordinal: i32) -> JValue {
    alloc(
        vm,
        "Ljava/math/RoundingMode;",
        Native::Enum {
            name: name.to_string(),
            ordinal,
        },
    )
    .unwrap_or(JValue::Null)
}

pub(crate) fn lazy_rounding_mode_up(vm: &mut Vm) -> JValue {
    rounding_mode(vm, "UP", 0)
}
pub(crate) fn lazy_rounding_mode_down(vm: &mut Vm) -> JValue {
    rounding_mode(vm, "DOWN", 1)
}
pub(crate) fn lazy_rounding_mode_ceiling(vm: &mut Vm) -> JValue {
    rounding_mode(vm, "CEILING", 2)
}
pub(crate) fn lazy_rounding_mode_floor(vm: &mut Vm) -> JValue {
    rounding_mode(vm, "FLOOR", 3)
}
pub(crate) fn lazy_rounding_mode_half_up(vm: &mut Vm) -> JValue {
    rounding_mode(vm, "HALF_UP", 4)
}
pub(crate) fn lazy_rounding_mode_half_down(vm: &mut Vm) -> JValue {
    rounding_mode(vm, "HALF_DOWN", 5)
}
pub(crate) fn lazy_rounding_mode_half_even(vm: &mut Vm) -> JValue {
    rounding_mode(vm, "HALF_EVEN", 6)
}
pub(crate) fn lazy_rounding_mode_unnecessary(vm: &mut Vm) -> JValue {
    rounding_mode(vm, "UNNECESSARY", 7)
}

/// All java.math native tables, grouped for `register`.
pub(crate) const MATH_TABLE: &[&[crate::vm::native::NativeEntry]] =
    &[biginteger::TABLE, bigdecimal::TABLE];
