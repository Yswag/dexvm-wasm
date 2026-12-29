//! Kotlin runtime support classes outside text/collections APIs.
pub(super) fn object_noop(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}
use crate::vm::native::*;

pub(super) fn enum_entries(vm: &mut Vm, args: &[JValue]) -> R {
    let entries = coll_elems(vm, args[0])?;
    list_alloc(vm, entries)
}
pub(super) fn boxing_box_boolean(vm: &mut Vm, args: &[JValue]) -> R {
    boxed(
        vm,
        "Ljava/lang/Boolean;",
        Native::BoolBox(int_of(vm, args[0]) != 0),
    )
}
pub(super) fn boxing_box_int(vm: &mut Vm, args: &[JValue]) -> R {
    boxed(
        vm,
        "Ljava/lang/Integer;",
        Native::IntBox(int_of(vm, args[0])),
    )
}
pub(super) fn boxing_box_long(vm: &mut Vm, args: &[JValue]) -> R {
    boxed(
        vm,
        "Ljava/lang/Long;",
        Native::LongBox(long_of(vm, args[0])),
    )
}
pub(super) fn boxing_identity(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}
pub(super) fn boxing_box_double(vm: &mut Vm, args: &[JValue]) -> R {
    boxed(
        vm,
        "Ljava/lang/Double;",
        Native::DoubleBox(double_of(vm, args[0])),
    )
}
pub(super) fn kotlin_random_default_next_int(vm: &mut Vm, args: &[JValue]) -> R {
    let first = if args.len() >= 2 && matches!(args[0], JValue::Obj(_)) {
        1
    } else {
        0
    };
    let (from, until) = if args.len() >= first + 2 {
        (args[first].as_int(), args[first + 1].as_int())
    } else if args.len() >= first + 1 {
        (0, args[first].as_int())
    } else {
        (0, 1)
    };
    if until <= from {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IllegalArgumentException;",
            "empty random range",
        )));
    }
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    Ok(JValue::Int(from + (seed % (until - from) as u32) as i32))
}
pub(super) fn kotlin_random_next_double(_vm: &mut Vm, _args: &[JValue]) -> R {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    Ok(JValue::Double(f64::from(seed % 1_000_000) / 1_000_000.0))
}

fn random_u64() -> u64 {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0x9E37_79B9_7F4A_7C15, |d| d.as_nanos() as u64);
    // xorshift64*: enough for chapter ids, nonces and shuffles.
    let mut x = seed | 1;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    x.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

fn random_byte_arg(args: &[JValue]) -> i32 {
    args.iter()
        .skip(1)
        .find_map(|v| match v {
            JValue::Int(i) => Some(*i),
            _ => None,
        })
        .unwrap_or(0)
}

/// wasm: `Random.nextBytes(Int)` — fills a fresh `[B`.
pub(super) fn kotlin_random_next_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let n = random_byte_arg(args).max(0) as usize;
    let mut x = random_u64();
    let mut bytes = Vec::with_capacity(n);
    for _ in 0..n {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        bytes.push(x as u8 as i8);
    }
    alloc(vm, "[B", Native::Array(ArrayData::Byte(bytes)))
}

pub(super) fn kotlin_random_next_long(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Long(random_u64() as i64))
}

pub(super) fn kotlin_random_next_float(_vm: &mut Vm, _args: &[JValue]) -> R {
    let bits = (random_u64() >> 40) as u32;
    Ok(JValue::Float((bits as f32) / (1u32 << 24) as f32))
}

pub(super) fn kotlin_random_next_boolean(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(random_u64() & 1 == 1)))
}

/// `Random.nextInt()` with no bounds.
pub(super) fn kotlin_random_next_int(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(random_u64() as i32))
}
pub(super) fn kotlin_random_kt_random(vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(opaque_inst(vm, "Lkotlin/random/Random;"))
}
pub(super) fn function_reference_init(vm: &mut Vm, args: &[JValue]) -> R {
    // (arity, receiver, owner, name, signature, flags)
    let receiver = args.get(2).copied().unwrap_or(JValue::Null);
    if let JValue::Obj(id) = args[0] {
        if let Some(object) = vm.arena.objects.get_mut(id as usize) {
            if let Some(slot) = object.fields.first_mut() {
                *slot = receiver;
            }
        }
    }
    Ok(JValue::Null)
}

pub(super) fn kotlin_reflection_class(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}
pub(super) fn kotlin_type_projection_invariant(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}
pub(super) fn exceptions_stack_trace_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let s = to_string_of(vm, args[0])?;
    Ok(new_str(vm, &s))
}
pub(super) fn exceptions_add_suppressed(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}
/// `thread(start, isDaemon, contextClassLoader, name, priority, block)`:
/// this VM has no real concurrency, so a "started" thread just runs its
/// block synchronously (and any exception it throws is swallowed, matching
/// a real thread's uncaught-exception-terminates-just-that-thread behavior).
pub(super) fn threads_kt_thread_default(vm: &mut Vm, args: &[JValue]) -> R {
    let start = args.first().map(|v| v.as_int() != 0).unwrap_or(true);
    let block = args[5];
    if start && !block.is_null() {
        let _ = vm.invoke_virtual_args(block, "invoke", "()Ljava/lang/Object;", vec![]);
    }
    alloc(vm, "Ljava/lang/Thread;", Native::Opaque)
}
// Math.round: floor(x + 0.5), saturating, NaN -> 0.
pub(super) fn mathkt_round_to_int_double(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(java_round_i32(double_of(vm, args[0]))))
}
pub(super) fn mathkt_round_to_int_float(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(java_round_i32(f64::from(float_of(vm, args[0])))))
}
pub(super) fn mathkt_round_to_long_double(vm: &mut Vm, args: &[JValue]) -> R {
    let x = double_of(vm, args[0]);
    Ok(JValue::Long(if x.is_nan() {
        0
    } else if x >= i64::MAX as f64 {
        i64::MAX
    } else if x <= i64::MIN as f64 {
        i64::MIN
    } else {
        (x + 0.5).floor() as i64
    }))
}
fn java_round_i32(x: f64) -> i32 {
    if x.is_nan() {
        0
    } else if x >= i32::MAX as f64 {
        i32::MAX
    } else if x <= i32::MIN as f64 {
        i32::MIN
    } else {
        (x + 0.5).floor() as i32
    }
}
pub(super) fn mathkt_truncate(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Double(double_of(vm, args[0]).trunc()))
}
pub(super) fn coroutines_suspended(vm: &mut Vm, _args: &[JValue]) -> R {
    // wasm: return a consistent singleton token so `=== COROUTINE_SUSPENDED` works.
    Ok(vm.coroutine_suspended_token())
}

pub(super) fn comparisons_compare_values(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(compare_values(vm, args[0], args[1])? as i32))
}

/// Null sorts before everything else.
fn compare_values(vm: &mut Vm, a: JValue, b: JValue) -> Result<Ordering, NatErr> {
    match (a.is_null_ref(), b.is_null_ref()) {
        (false, false) => java_cmp(vm, a, b),
        (a_null, b_null) => Ok(b_null.cmp(&a_null)),
    }
}

fn make_comparator(vm: &mut Vm, selectors: Vec<JValue>, descending: bool) -> R {
    alloc(
        vm,
        "Ljava/util/Comparator;",
        Native::Comparator {
            selectors,
            descending,
        },
    )
}

pub(super) fn comparisons_compare_by(vm: &mut Vm, args: &[JValue]) -> R {
    let selectors = coll_elems(vm, args[0])?;
    make_comparator(vm, selectors, false)
}

pub(super) fn comparisons_compare_by_single(vm: &mut Vm, args: &[JValue]) -> R {
    make_comparator(vm, vec![args[0]], false)
}

pub(super) fn comparisons_compare_by_descending(vm: &mut Vm, args: &[JValue]) -> R {
    make_comparator(vm, vec![args[0]], true)
}

pub(crate) fn comparator_op(vm: &mut Vm, op: ComparatorOp) -> R {
    alloc(vm, "Ljava/util/Comparator;", Native::ComparatorOp(op))
}

/// Runs `comparator`; null is the natural order, as `TreeMap()` has it.
pub(crate) fn compare_with(
    vm: &mut Vm,
    comparator: JValue,
    a: JValue,
    b: JValue,
) -> Result<Ordering, NatErr> {
    if comparator.is_null_ref() {
        return java_cmp(vm, a, b);
    }
    let sig = "(Ljava/lang/Object;Ljava/lang/Object;)I";
    let order = inv_virt(vm, comparator, "compare", sig, &[a, b])?;
    Ok(int_of(vm, order).cmp(&0))
}

fn comparisons_reverse_order(vm: &mut Vm, _args: &[JValue]) -> R {
    comparator_op(vm, ComparatorOp::Reverse)
}

fn comparisons_natural_order(vm: &mut Vm, _args: &[JValue]) -> R {
    comparator_op(vm, ComparatorOp::Natural)
}

fn comparisons_then(vm: &mut Vm, args: &[JValue]) -> R {
    comparator_op(vm, ComparatorOp::Then(args[0], args[1]))
}

fn comparator_reversed(vm: &mut Vm, args: &[JValue]) -> R {
    comparator_op(vm, ComparatorOp::Reversed(args[0]))
}

fn strings_case_insensitive_order(vm: &mut Vm, _args: &[JValue]) -> R {
    comparator_op(vm, ComparatorOp::IgnoreCase)
}

pub(crate) fn lazy_type_projection_companion(vm: &mut Vm) -> JValue {
    opaque_inst(vm, "Lkotlin/reflect/KTypeProjection$Companion;")
}

fn compare_op(vm: &mut Vm, op: ComparatorOp, a: JValue, b: JValue) -> Result<Ordering, NatErr> {
    Ok(match op {
        ComparatorOp::Natural => java_cmp(vm, a, b)?,
        ComparatorOp::Reverse => java_cmp(vm, b, a)?,
        ComparatorOp::IgnoreCase => {
            let (a, b) = (jstr(vm, a)?.to_lowercase(), jstr(vm, b)?.to_lowercase());
            utf16_cmp(&a, &b)
        }
        ComparatorOp::Then(first, second) => match compare_with(vm, first, a, b)? {
            Ordering::Equal => compare_with(vm, second, a, b)?,
            order => order,
        },
        ComparatorOp::Reversed(inner) => compare_with(vm, inner, b, a)?,
    })
}

pub(super) fn comparator_compare(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::ComparatorOp(op)) = payload(vm, args[0]) {
        let op = *op;
        return Ok(JValue::Int(compare_op(vm, op, args[1], args[2])? as i32));
    }
    let (selectors, descending) = match payload(vm, args[0]) {
        Some(Native::Comparator {
            selectors,
            descending,
        }) => (selectors.clone(), *descending),
        _ => return Err(npe(vm)),
    };
    let (a, b) = (args[1], args[2]);
    for selector in selectors {
        let av = vm
            .invoke_virtual_args(selector, "invoke", "(Ljava/lang/Object;)Ljava/lang/Object;", vec![a])
            .map_err(nat_fatal)?;
        let bv = vm
            .invoke_virtual_args(selector, "invoke", "(Ljava/lang/Object;)Ljava/lang/Object;", vec![b])
            .map_err(nat_fatal)?;
        let ord = compare_values(vm, av, bv)?;
        if ord != Ordering::Equal {
            let ord = if descending {
                match ord {
                    Ordering::Less => Ordering::Greater,
                    Ordering::Greater => Ordering::Less,
                    Ordering::Equal => Ordering::Equal,
                }
            } else {
                ord
            };
            return Ok(JValue::Int(match ord {
                Ordering::Less => -1,
                Ordering::Equal => 0,
                Ordering::Greater => 1,
            }));
        }
    }
    Ok(JValue::Int(0))
}

pub(super) fn comparisons_max_of(vm: &mut Vm, args: &[JValue]) -> R {
    let a = args[0];
    let b = args[1];
    match java_cmp(vm, a, b)? {
        Ordering::Less => Ok(b),
        _ => Ok(a),
    }
}

pub(super) fn comparisons_min_of(vm: &mut Vm, args: &[JValue]) -> R {
    match java_cmp(vm, args[0], args[1])? {
        Ordering::Greater => Ok(args[1]),
        _ => Ok(args[0]),
    }
}

pub(super) fn comparisons_max_of3(vm: &mut Vm, args: &[JValue]) -> R {
    let mut best = args[0];
    for v in [args[1], args[2]] {
        if java_cmp(vm, v, best)? == Ordering::Greater {
            best = v;
        }
    }
    Ok(best)
}

// wasm: kotlin.uuid.Uuid, held as its canonical string.
pub(crate) fn lazy_uuid_companion(vm: &mut Vm) -> JValue {
    opaque_inst(vm, "Lkotlin/uuid/Uuid$Companion;")
}
fn kotlin_uuid_random(vm: &mut Vm, _args: &[JValue]) -> R {
    let uuid = crate::vm::native::java::random_uuid_string();
    alloc(vm, "Lkotlin/uuid/Uuid;", Native::Str(uuid))
}
fn kotlin_uuid_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let uuid = jstr(vm, args[0])?;
    Ok(new_str(vm, &uuid))
}
fn kotlin_uuid_to_hex_string(vm: &mut Vm, args: &[JValue]) -> R {
    let uuid = jstr(vm, args[0])?.replace('-', "");
    Ok(new_str(vm, &uuid))
}

pub(crate) fn opaque_inst(vm: &mut Vm, desc: &str) -> JValue {
    let Ok(class) = vm.ensure_class_by_desc(desc) else {
        return JValue::Null;
    };
    JValue::Obj(vm.arena.alloc(class, Vec::new(), Some(Native::Opaque)))
}

/// wasm: `kotlin.random.Random.Default` static field (1.6 sources read it
/// directly instead of calling `RandomKt.Random`).
pub(crate) fn lazy_random_default(vm: &mut Vm) -> JValue {
    opaque_inst(vm, "Lkotlin/random/Random$Default;")
}

/// wasm: `kotlin.jvm.internal.StringCompanionObject.INSTANCE` (1.6 sources
/// read it directly when comparing case-insensitively).
pub(crate) fn lazy_string_companion_object(vm: &mut Vm) -> JValue {
    opaque_inst(vm, "Lkotlin/jvm/internal/StringCompanionObject;")
}
pub(crate) fn lazy_int_companion_object(vm: &mut Vm) -> JValue {
    opaque_inst(vm, "Lkotlin/jvm/internal/IntCompanionObject;")
}
pub(crate) fn lazy_float_companion_object(vm: &mut Vm) -> JValue {
    opaque_inst(vm, "Lkotlin/jvm/internal/FloatCompanionObject;")
}
pub(crate) fn lazy_double_companion_object(vm: &mut Vm) -> JValue {
    opaque_inst(vm, "Lkotlin/jvm/internal/DoubleCompanionObject;")
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Lkotlin/uuid/Uuid$Companion;", "random", "()Lkotlin/uuid/Uuid;", true, kotlin_uuid_random),
    ne!("Lkotlin/uuid/Uuid;", "toString", "()Ljava/lang/String;", true, kotlin_uuid_to_string),
    ne!("Lkotlin/uuid/Uuid;", "toHexString", "()Ljava/lang/String;", true, kotlin_uuid_to_hex_string),
    ne!("Lkotlin/NoWhenBranchMatchedException;", "<init>", "()V", true, object_noop),
    ne!("Lkotlin/enums/EnumEntriesKt;", "enumEntries", "([Ljava/lang/Enum;)Lkotlin/enums/EnumEntries;", false, enum_entries),
    ne!("Lkotlin/coroutines/jvm/internal/Boxing;", "boxBoolean", "(Z)Ljava/lang/Boolean;", false, boxing_box_boolean),
    ne!("Lkotlin/coroutines/jvm/internal/Boxing;", "boxInt", "(I)Ljava/lang/Integer;", false, boxing_box_int),
    ne!("Lkotlin/coroutines/jvm/internal/Boxing;", "boxFloat", "(F)Ljava/lang/Float;", false, boxing_identity),
    ne!("Lkotlin/coroutines/jvm/internal/Boxing;", "boxLong", "(J)Ljava/lang/Long;", false, boxing_box_long),
    ne!("Lkotlin/coroutines/jvm/internal/Boxing;", "boxChar", "(C)Ljava/lang/Character;", false, boxing_identity),
    ne!("Lkotlin/coroutines/jvm/internal/Boxing;", "boxDouble", "(D)Ljava/lang/Double;", false, boxing_box_double),
    ne!("Lkotlin/random/Random$Default;", "nextDouble", "()D", true, kotlin_random_next_double),
    // wasm: rest of the Random surface used by 1.6 sources (nonces/ids).
    ne!("Lkotlin/random/Random$Default;", "nextBytes", "(I)[B", true, kotlin_random_next_bytes),
    ne!("Lkotlin/random/Random$Default;", "nextLong", "()J", true, kotlin_random_next_long),
    ne!("Lkotlin/random/Random$Default;", "nextFloat", "()F", true, kotlin_random_next_float),
    ne!("Lkotlin/random/Random$Default;", "nextBoolean", "()Z", true, kotlin_random_next_boolean),
    ne!("Lkotlin/random/Random$Default;", "nextInt", "()I", true, kotlin_random_next_int),
    ne!("Lkotlin/random/Random;", "nextBytes", "(I)[B", true, kotlin_random_next_bytes),
    ne!("Lkotlin/random/Random;", "nextLong", "()J", true, kotlin_random_next_long),
    ne!("Lkotlin/random/Random;", "nextFloat", "()F", true, kotlin_random_next_float),
    ne!("Lkotlin/random/Random;", "nextBoolean", "()Z", true, kotlin_random_next_boolean),
    ne!("Lkotlin/random/Random;", "nextInt", "()I", true, kotlin_random_next_int),
    ne!("Lkotlin/random/RandomKt;", "Random", "(J)Lkotlin/random/Random;", false, kotlin_random_kt_random),
    ne!("Lkotlin/jvm/internal/Reflection;", "getOrCreateKotlinClass", "(Ljava/lang/Class;)Lkotlin/reflect/KClass;", false, kotlin_reflection_class),
    ne!("Lkotlin/jvm/internal/Reflection;", "typeOf", "(Ljava/lang/Class;)Lkotlin/reflect/KType;", false, kotlin_reflection_class),
    ne!("Lkotlin/jvm/internal/Reflection;", "typeOf", "(Ljava/lang/Class;Lkotlin/reflect/KTypeProjection;)Lkotlin/reflect/KType;", false, kotlin_reflection_class),
    ne!("Lkotlin/jvm/internal/Reflection;", "nullableTypeOf", "(Ljava/lang/Class;)Lkotlin/reflect/KType;", false, kotlin_reflection_class),
    ne!("Lkotlin/reflect/KTypeProjection$Companion;", "invariant", "(Lkotlin/reflect/KType;)Lkotlin/reflect/KTypeProjection;", true, kotlin_type_projection_invariant),
    ne!("Ljava/lang/Class;", "getClassifier", "()Lkotlin/reflect/KClassifier;", true, kotlin_reflection_class),
    ne!("Lkotlin/reflect/KType;", "getClassifier", "()Lkotlin/reflect/KClassifier;", true, kotlin_reflection_class),
    ne!("Lkotlin/ExceptionsKt;", "stackTraceToString", "(Ljava/lang/Throwable;)Ljava/lang/String;", false, exceptions_stack_trace_to_string),
    ne!("Lkotlin/ExceptionsKt;", "addSuppressed", "(Ljava/lang/Throwable;Ljava/lang/Throwable;)V", false, exceptions_add_suppressed),
    ne!("Lkotlin/concurrent/ThreadsKt;", "thread$default", "(ZZLjava/lang/ClassLoader;Ljava/lang/String;ILkotlin/jvm/functions/Function0;ILjava/lang/Object;)Ljava/lang/Thread;", false, threads_kt_thread_default),
    ne!("Lkotlin/math/MathKt;", "roundToInt", "(D)I", false, mathkt_round_to_int_double),
    ne!("Lkotlin/math/MathKt;", "roundToInt", "(F)I", false, mathkt_round_to_int_float),
    ne!("Lkotlin/math/MathKt;", "roundToLong", "(D)J", false, mathkt_round_to_long_double),
    ne!("Lkotlin/math/MathKt;", "truncate", "(D)D", false, mathkt_truncate),
    ne!("Lkotlin/comparisons/ComparisonsKt;", "maxOf", "(Ljava/lang/Comparable;Ljava/lang/Comparable;)Ljava/lang/Comparable;", false, comparisons_max_of),
    ne!("Lkotlin/jvm/internal/TypeIntrinsics;", "asMutableCollection", "(Ljava/lang/Object;)Ljava/util/Collection;", false, boxing_identity),
    ne!("Lkotlin/comparisons/ComparisonsKt;", "minOf", "(Ljava/lang/Comparable;Ljava/lang/Comparable;)Ljava/lang/Comparable;", false, comparisons_min_of),
    ne!("Lkotlin/comparisons/ComparisonsKt;", "maxOf", "(Ljava/lang/Comparable;Ljava/lang/Comparable;Ljava/lang/Comparable;)Ljava/lang/Comparable;", false, comparisons_max_of3),
    ne!("Lkotlin/comparisons/ComparisonsKt;", "compareValues", "(Ljava/lang/Comparable;Ljava/lang/Comparable;)I", false, comparisons_compare_values),
    ne!("Lkotlin/comparisons/ComparisonsKt;", "compareBy", "([Lkotlin/jvm/functions/Function1;)Ljava/util/Comparator;", false, comparisons_compare_by),
    ne!("Lkotlin/comparisons/ComparisonsKt;", "compareBy", "(Lkotlin/jvm/functions/Function1;)Ljava/util/Comparator;", false, comparisons_compare_by_single),
    ne!("Lkotlin/comparisons/ComparisonsKt;", "compareByDescending", "(Lkotlin/jvm/functions/Function1;)Ljava/util/Comparator;", false, comparisons_compare_by_descending),
    ne!("Ljava/util/Comparator;", "compare", "(Ljava/lang/Object;Ljava/lang/Object;)I", true, comparator_compare),
    ne!("Ljava/util/Comparator;", "reversed", "()Ljava/util/Comparator;", true, comparator_reversed),
    ne!("Lkotlin/comparisons/ComparisonsKt;", "reverseOrder", "()Ljava/util/Comparator;", false, comparisons_reverse_order),
    ne!("Lkotlin/comparisons/ComparisonsKt;", "naturalOrder", "()Ljava/util/Comparator;", false, comparisons_natural_order),
    ne!("Lkotlin/comparisons/ComparisonsKt;", "then", "(Ljava/util/Comparator;Ljava/util/Comparator;)Ljava/util/Comparator;", false, comparisons_then),
    ne!("Lkotlin/comparisons/ComparisonsKt;", "reversed", "(Ljava/util/Comparator;)Ljava/util/Comparator;", false, comparator_reversed),
    ne!("Lkotlin/text/StringsKt;", "getCASE_INSENSITIVE_ORDER", "(Lkotlin/jvm/internal/StringCompanionObject;)Ljava/util/Comparator;", false, strings_case_insensitive_order),
    ne!("Lkotlin/random/Random;", "nextInt", "(I)I", true, kotlin_random_default_next_int),
    ne!("Lkotlin/random/Random;", "nextInt", "(II)I", true, kotlin_random_default_next_int),
    ne!("Lkotlin/random/Random$Default;", "nextInt", "(I)I", true, kotlin_random_default_next_int),
    ne!("Lkotlin/random/Random$Default;", "nextInt", "(II)I", true, kotlin_random_default_next_int),
    ne!("Lkotlin/jvm/internal/DefaultConstructorMarker;", "<init>", "()V", true, object_noop),
    ne!("Lkotlin/jvm/internal/Lambda;", "<init>", "(I)V", true, object_noop),
    ne!("Lkotlin/jvm/internal/FunctionReferenceImpl;", "<init>", "(ILjava/lang/Object;Ljava/lang/Class;Ljava/lang/String;Ljava/lang/String;I)V", true, function_reference_init),
    ne!("Lkotlin/coroutines/intrinsics/IntrinsicsKt;", "getCOROUTINE_SUSPENDED", "()Ljava/lang/Object;", false, coroutines_suspended),
    // wasm: no dispatchers, so a continuation is its own intercepted form.
    ne!("Lkotlin/coroutines/intrinsics/IntrinsicsKt;", "intercepted", "(Lkotlin/coroutines/Continuation;)Lkotlin/coroutines/Continuation;", false, boxing_identity),
    ne!("Lkotlin/coroutines/jvm/internal/DebugProbesKt;", "probeCoroutineSuspended", "(Lkotlin/coroutines/Continuation;)V", false, object_noop),
];
