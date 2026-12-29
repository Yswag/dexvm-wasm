//! Kotlin JVM intrinsic helpers.
use crate::vm::native::*;

fn are_equal(vm: &mut Vm, args: &[JValue]) -> R {
    // Null comes as `Null` or as `Int(0)`, depending on where it was made.
    if args[0].is_null_ref() && args[1].is_null_ref() {
        return Ok(JValue::Int(1));
    }
    Ok(JValue::Int(i32::from(java_equals(vm, args[0], args[1])?)))
}
fn are_equal_double(vm: &mut Vm, args: &[JValue]) -> R {
    let boxed_null = |v: JValue| v.is_null_ref() && !matches!(v, JValue::Double(_));
    let equal = !args.iter().any(|v| boxed_null(*v))
        && double_of(vm, args[0]) == double_of(vm, args[1]);
    Ok(JValue::Int(i32::from(equal)))
}
fn check_not_null_parameter(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        let name = jstr(vm, args[1]).unwrap_or_else(|_| "parameter".into());
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/NullPointerException;",
            format!("{name} must not be null"),
        )));
    }
    Ok(JValue::Null)
}
fn check_not_null(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    Ok(JValue::Null)
}
pub(super) fn throw_uninitialized(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0]).unwrap_or_else(|_| "property".into());
    Err(NatErr::Throw(vm.throwable_of(
        "Lkotlin/UninitializedPropertyAccessException;",
        format!("lateinit property {name} has not been initialized"),
    )))
}
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Lkotlin/jvm/internal/Intrinsics;", "checkNotNull", "(Ljava/lang/Object;)V", false, check_not_null),
    ne!("Lkotlin/jvm/internal/Intrinsics;", "checkNotNull", "(Ljava/lang/Object;Ljava/lang/String;)V", false, check_not_null),
    ne!("Lkotlin/jvm/internal/Intrinsics;", "checkNotNullExpressionValue", "(Ljava/lang/Object;Ljava/lang/String;)V", false, check_not_null),
    ne!("Lkotlin/jvm/internal/Intrinsics;", "areEqual", "(DLjava/lang/Double;)Z", false, are_equal_double),
    ne!(
        "Lkotlin/jvm/internal/Intrinsics;",
        "areEqual",
        "(Ljava/lang/Double;D)Z",
        false,
        are_equal_double
    ),
    ne!(
        "Lkotlin/jvm/internal/Intrinsics;",
        "areEqual",
        "(Ljava/lang/Object;Ljava/lang/Object;)Z",
        false,
        are_equal
    ),
    ne!(
        "Lkotlin/jvm/internal/Intrinsics;",
        "checkNotNullParameter",
        "(Ljava/lang/Object;Ljava/lang/String;)V",
        false,
        check_not_null_parameter
    ),
    ne!(
        "Lkotlin/jvm/internal/Intrinsics;",
        "throwUninitializedPropertyAccessException",
        "(Ljava/lang/String;)V",
        false,
        throw_uninitialized
    ),
];
