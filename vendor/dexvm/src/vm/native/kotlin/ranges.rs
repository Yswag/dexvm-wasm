//! Kotlin ranges and primitive iterator registrations.
use crate::vm::native::*;

pub(super) fn rangeskt_until(vm: &mut Vm, args: &[JValue]) -> R {
    let first = int_of(vm, args[0]);
    let to = int_of(vm, args[1]);
    let (start, last) = if to == i32::MIN {
        (1, 0)
    } else {
        (first, to - 1)
    };
    alloc(
        vm,
        "Lkotlin/ranges/IntRange;",
        Native::IntRange(start, last),
    )
}

/// wasm: `iterator()` of the integer ranges: the iterator holds its own copy of
/// the bounds and uses it as the cursor.
pub(super) fn range_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    let (class, cursor) = match payload(vm, args[0]) {
        Some(Native::IntRange(f, l)) => {
            ("Lkotlin/collections/IntIterator;", Native::IntRange(*f, *l))
        }
        Some(Native::IntProgression(f, l, step)) => (
            "Lkotlin/collections/IntIterator;",
            Native::IntProgression(*f, *l, *step),
        ),
        Some(Native::CharRange(f, l)) => {
            ("Lkotlin/collections/CharIterator;", Native::CharRange(*f, *l))
        }
        Some(Native::LongRange(f, l)) => {
            ("Lkotlin/collections/LongIterator;", Native::LongRange(*f, *l))
        }
        _ => return Err(npe(vm)),
    };
    alloc(vm, class, cursor)
}

/// Advances a range cursor; the last step empties it instead of moving past
/// the end, which could overflow.
pub(super) fn range_iterator_next(vm: &mut Vm, args: &[JValue]) -> R {
    let value = match payload_mut(vm, args[0]) {
        Some(Native::IntRange(f, l) | Native::CharRange(f, l)) if *f <= *l => {
            let value = *f;
            if value == *l {
                (*f, *l) = (1, 0);
            } else {
                *f += 1;
            }
            JValue::Int(value)
        }
        Some(Native::IntProgression(f, l, step))
            if (*step > 0 && *f <= *l) || (*step < 0 && *f >= *l) =>
        {
            let value = *f;
            match value.checked_add(*step) {
                Some(next) => *f = next,
                None => (*f, *l, *step) = (1, 0, 1),
            }
            JValue::Int(value)
        }
        Some(Native::LongRange(f, l)) if *f <= *l => {
            let value = *f;
            if value == *l {
                (*f, *l) = (1, 0);
            } else {
                *f += 1;
            }
            JValue::Long(value)
        }
        Some(
            Native::IntRange(..)
            | Native::IntProgression(..)
            | Native::CharRange(..)
            | Native::LongRange(..),
        ) => return Err(no_such_elem(vm)),
        _ => return Err(npe(vm)),
    };
    Ok(value)
}

fn range_iterator_next_boxed(vm: &mut Vm, args: &[JValue]) -> R {
    let is_char = matches!(payload(vm, args[0]), Some(Native::CharRange(..)));
    match range_iterator_next(vm, args)? {
        JValue::Int(v) if is_char => {
            boxed(vm, "Ljava/lang/Character;", Native::CharBox(v as u16))
        }
        JValue::Int(v) => boxed(vm, "Ljava/lang/Integer;", Native::IntBox(v)),
        JValue::Long(v) => boxed(vm, "Ljava/lang/Long;", Native::LongBox(v)),
        value => Ok(value),
    }
}

pub(super) fn range_iterator_has_next(vm: &mut Vm, args: &[JValue]) -> R {
    let has_next = match payload(vm, args[0]) {
        Some(Native::IntRange(f, l) | Native::CharRange(f, l)) => f <= l,
        Some(Native::IntProgression(f, l, step)) => {
            if *step > 0 {
                f <= l
            } else {
                f >= l
            }
        }
        Some(Native::LongRange(f, l)) => f <= l,
        _ => return Err(npe(vm)),
    };
    Ok(JValue::Int(i32::from(has_next)))
}

pub(super) fn int_range_init(vm: &mut Vm, args: &[JValue]) -> R {
    let first = int_of(vm, args[1]);
    let last = int_of(vm, args[2]);
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::IntRange(dst_first, dst_last) => {
            *dst_first = first;
            *dst_last = last;
        }
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(super) fn int_range_get_first(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::IntRange(f, _)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Int(*f))
}

pub(super) fn int_range_get_last(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::IntRange(_, l)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Int(*l))
}

pub(super) fn int_iterator_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::IntRange(f, l) => {
            *f = 0;
            *l = 0;
        }
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

fn coerce_at_least(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(args[0].as_int().max(args[1].as_int())))
}
fn coerce_in(vm: &mut Vm, args: &[JValue]) -> R {
    let value = int_of(vm, args[0]);
    let (min, max) = (int_of(vm, args[1]), int_of(vm, args[2]));
    if min > max {
        return Err(iae(
            vm,
            format!("Cannot coerce value to an empty range: maximum {max} is less than minimum {min}."),
        ));
    }
    Ok(JValue::Int(value.max(min).min(max)))
}
pub(super) fn progression_last_element(_vm: &mut Vm, args: &[JValue]) -> R {
    let (first, last, step) = (args[0].as_int(), args[1].as_int(), args[2].as_int());
    if step == 0 {
        return Ok(JValue::Int(last));
    }
    Ok(JValue::Int(if step > 0 {
        last - (last - first).rem_euclid(step)
    } else {
        last + (first - last).rem_euclid(-step)
    }))
}

fn progression_bounds(vm: &mut Vm, v: JValue) -> Result<(i32, i32, i32), NatErr> {
    match payload(vm, v) {
        Some(Native::IntProgression(first, last, step)) => Ok((*first, *last, *step)),
        Some(Native::IntRange(first, last)) => Ok((*first, *last, 1)),
        _ => Err(npe(vm)),
    }
}

pub(super) fn rangeskt_down_to(vm: &mut Vm, args: &[JValue]) -> R {
    let first = int_of(vm, args[0]);
    let last = int_of(vm, args[1]);
    alloc(
        vm,
        "Lkotlin/ranges/IntProgression;",
        Native::IntProgression(first, last, -1),
    )
}

pub(super) fn progression_step(vm: &mut Vm, args: &[JValue]) -> R {
    let (first, last, old_step) = progression_bounds(vm, args[0])?;
    let step = int_of(vm, args[1]);
    if step <= 0 {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IllegalArgumentException;",
            &format!("Step must be positive, was: {step}"),
        )));
    }
    // Real Kotlin `IntProgression.step`: the direction follows the
    // original progression and the last element is recomputed so the
    // stepped progression covers only values reachable by the new step
    // (e.g. `(0 until 20).step(5)` has last 15, not 19).
    let step = if old_step > 0 { step } else { -step };
    let new_last = if step > 0 {
        if first >= last {
            last
        } else {
            last - (last - first).rem_euclid(step)
        }
    } else if first <= last {
        last
    } else {
        last + (first - last).rem_euclid(-step)
    };
    alloc(
        vm,
        "Lkotlin/ranges/IntProgression;",
        Native::IntProgression(first, new_last, step),
    )
}

pub(super) fn progression_reversed(vm: &mut Vm, args: &[JValue]) -> R {
    let (first, last, step) = progression_bounds(vm, args[0])?;
    if step == i32::MIN {
        return Err(NatErr::Throw(
            vm.throwable_of("Ljava/lang/ArithmeticException;", "step overflow"),
        ));
    }
    alloc(
        vm,
        "Lkotlin/ranges/IntProgression;",
        Native::IntProgression(last, first, -step),
    )
}

pub(super) fn progression_get_first(vm: &mut Vm, args: &[JValue]) -> R {
    let (first, _, _) = progression_bounds(vm, args[0])?;
    Ok(JValue::Int(first))
}

pub(super) fn progression_get_last(vm: &mut Vm, args: &[JValue]) -> R {
    let (_, last, _) = progression_bounds(vm, args[0])?;
    Ok(JValue::Int(last))
}

pub(super) fn progression_get_step(vm: &mut Vm, args: &[JValue]) -> R {
    let (_, _, step) = progression_bounds(vm, args[0])?;
    Ok(JValue::Int(step))
}

fn progression_bound_box(vm: &mut Vm, v: JValue, pick_last: bool) -> R {
    let (first, last, _) = progression_bounds(vm, v)?;
    boxed(
        vm,
        "Ljava/lang/Integer;",
        Native::IntBox(if pick_last { last } else { first }),
    )
}

pub(super) fn progression_get_start(vm: &mut Vm, args: &[JValue]) -> R {
    progression_bound_box(vm, args[0], false)
}

pub(super) fn progression_get_end_inclusive(vm: &mut Vm, args: &[JValue]) -> R {
    progression_bound_box(vm, args[0], true)
}

pub(super) fn char_range_init(vm: &mut Vm, args: &[JValue]) -> R {
    let first = int_of(vm, args[1]);
    let last = int_of(vm, args[2]);
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::CharRange(dst_first, dst_last) => {
            *dst_first = first;
            *dst_last = last;
        }
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(super) fn char_range_get_first(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::CharRange(f, _)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Int(*f))
}

pub(super) fn char_range_get_last(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::CharRange(_, l)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Int(*l))
}

pub(super) fn long_range_init(vm: &mut Vm, args: &[JValue]) -> R {
    let first = long_of(vm, args[1]);
    let last = long_of(vm, args[2]);
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::LongRange(dst_first, dst_last) => {
            *dst_first = first;
            *dst_last = last;
        }
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(super) fn long_range_get_first(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::LongRange(f, _)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Long(*f))
}

pub(super) fn long_range_get_last(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::LongRange(_, l)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Long(*l))
}

pub(super) fn rangeskt_until_long(vm: &mut Vm, args: &[JValue]) -> R {
    let first = long_of(vm, args[0]);
    let to = long_of(vm, args[1]);
    let (start, last) = if to == i64::MIN {
        (1, 0)
    } else {
        (first, to - 1)
    };
    alloc(
        vm,
        "Lkotlin/ranges/LongRange;",
        Native::LongRange(start, last),
    )
}

pub(super) fn rangeskt_until_char(vm: &mut Vm, args: &[JValue]) -> R {
    let first = int_of(vm, args[0]);
    let to = int_of(vm, args[1]);
    let (start, last) = if to <= 0 { (1, 0) } else { (first, to - 1) };
    alloc(
        vm,
        "Lkotlin/ranges/CharRange;",
        Native::CharRange(start, last),
    )
}

// wasm: `RangesKt.rangeUntil(Comparable, Comparable) -> OpenEndRange`
pub(super) fn rangeskt_range_until_comparable(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlin/ranges/ComparableOpenEndRange;",
        Native::ComparableOpenEndRange {
            start: args[0],
            end_exclusive: args[1],
        },
    )
}

pub(super) fn rangeskt_range_until_float(vm: &mut Vm, args: &[JValue]) -> R {
    let start = boxed(vm, "Ljava/lang/Float;", Native::FloatBox(float_of(vm, args[0])))?;
    let end_exclusive = boxed(vm, "Ljava/lang/Float;", Native::FloatBox(float_of(vm, args[1])))?;
    alloc(
        vm,
        "Lkotlin/ranges/ComparableOpenEndRange;",
        Native::ComparableOpenEndRange {
            start,
            end_exclusive,
        },
    )
}

pub(super) fn rangeskt_range_until_double(vm: &mut Vm, args: &[JValue]) -> R {
    let start = boxed(vm, "Ljava/lang/Double;", Native::DoubleBox(double_of(vm, args[0])))?;
    let end_exclusive = boxed(vm, "Ljava/lang/Double;", Native::DoubleBox(double_of(vm, args[1])))?;
    alloc(
        vm,
        "Lkotlin/ranges/ComparableOpenEndRange;",
        Native::ComparableOpenEndRange {
            start,
            end_exclusive,
        },
    )
}

pub(super) fn open_end_range_get_start(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::ComparableOpenEndRange { start, .. }) => Ok(*start),
        Some(Native::IntRange(f, _)) => boxed(vm, "Ljava/lang/Integer;", Native::IntBox(*f)),
        Some(Native::LongRange(f, _)) => boxed(vm, "Ljava/lang/Long;", Native::LongBox(*f)),
        Some(Native::CharRange(f, _)) => boxed(vm, "Ljava/lang/Character;", Native::CharBox(*f as u16)),
        _ => Err(npe(vm)),
    }
}

pub(super) fn open_end_range_get_end_exclusive(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::ComparableOpenEndRange { end_exclusive, .. }) => Ok(*end_exclusive),
        Some(Native::IntRange(_, l)) => {
            let l = *l;
            if l == i32::MAX {
                return Err(NatErr::Throw(vm.throwable_of(
                    "Ljava/lang/IllegalStateException;",
                    "Cannot return the exclusive upper bound of a range that includes MAX_VALUE.",
                )));
            }
            boxed(vm, "Ljava/lang/Integer;", Native::IntBox(l + 1))
        }
        Some(Native::LongRange(_, l)) => {
            let l = *l;
            if l == i64::MAX {
                return Err(NatErr::Throw(vm.throwable_of(
                    "Ljava/lang/IllegalStateException;",
                    "Cannot return the exclusive upper bound of a range that includes MAX_VALUE.",
                )));
            }
            boxed(vm, "Ljava/lang/Long;", Native::LongBox(l + 1))
        }
        Some(Native::CharRange(_, l)) => {
            let l = *l;
            if l >= u16::MAX as i32 {
                return Err(NatErr::Throw(vm.throwable_of(
                    "Ljava/lang/IllegalStateException;",
                    "Cannot return the exclusive upper bound of a range that includes MAX_VALUE.",
                )));
            }
            boxed(vm, "Ljava/lang/Character;", Native::CharBox((l + 1) as u16))
        }
        _ => Err(npe(vm)),
    }
}

pub(super) fn open_end_range_is_empty(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::ComparableOpenEndRange {
            start,
            end_exclusive,
        }) => {
            let (start, end_exclusive) = (*start, *end_exclusive);
            let ord = java_cmp(vm, start, end_exclusive)?;
            Ok(JValue::Int(i32::from(ord != Ordering::Less)))
        }
        Some(Native::IntRange(f, l)) => Ok(JValue::Int(i32::from(f > l))),
        Some(Native::LongRange(f, l)) => Ok(JValue::Int(i32::from(f > l))),
        Some(Native::CharRange(f, l)) => Ok(JValue::Int(i32::from(f > l))),
        _ => Err(npe(vm)),
    }
}

pub(super) fn open_end_range_contains(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::ComparableOpenEndRange {
            start,
            end_exclusive,
        }) => {
            let (start, end_exclusive) = (*start, *end_exclusive);
            let value = args[1];
            let ge_start = java_cmp(vm, value, start)? != Ordering::Less;
            let lt_end = if ge_start {
                java_cmp(vm, value, end_exclusive)? == Ordering::Less
            } else {
                false
            };
            Ok(JValue::Int(i32::from(ge_start && lt_end)))
        }
        Some(Native::IntRange(f, l)) => {
            let (f, l) = (*f, *l);
            let v = int_of(vm, args[1]);
            Ok(JValue::Int(i32::from(v >= f && v <= l)))
        }
        Some(Native::LongRange(f, l)) => {
            let (f, l) = (*f, *l);
            let v = long_of(vm, args[1]);
            Ok(JValue::Int(i32::from(v >= f && v <= l)))
        }
        Some(Native::CharRange(f, l)) => {
            let (f, l) = (*f, *l);
            let v = int_of(vm, args[1]);
            Ok(JValue::Int(i32::from(v >= f && v <= l)))
        }
        _ => Err(npe(vm)),
    }
}

pub(super) fn long_range_get_end_inclusive(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::LongRange(_, l)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    let l = *l;
    boxed(vm, "Ljava/lang/Long;", Native::LongBox(l))
}

pub(super) fn char_range_get_end_inclusive(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::CharRange(_, l)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    let l = *l;
    boxed(vm, "Ljava/lang/Character;", Native::CharBox(l as u16))
}

pub(super) fn rangeskt_random(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::IntRange(first, last)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    if first > last {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IllegalArgumentException;",
            "empty random range",
        )));
    }
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    Ok(JValue::Int(
        first + (seed % (last - first + 1) as u32) as i32,
    ))
}

fn coerce_at_most(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(args[0].as_int().min(args[1].as_int())))
}
fn coerce_at_least_long(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Long(long_of(vm, args[0]).max(long_of(vm, args[1]))))
}
fn coerce_in_closed_range(vm: &mut Vm, args: &[JValue]) -> R {
    let value = int_of(vm, args[0]);
    let start = vm
        .invoke_virtual(args[1], "getStart", "()Ljava/lang/Comparable;")
        .map_err(nat_fatal)
        .and_then(|v| Ok::<i32, NatErr>(int_of(vm, v)))?;
    let end = vm
        .invoke_virtual(args[1], "getEndInclusive", "()Ljava/lang/Comparable;")
        .map_err(nat_fatal)
        .and_then(|v| Ok::<i32, NatErr>(int_of(vm, v)))?;
    Ok(JValue::Int(value.max(start).min(end)))
}

fn coerce_at_least_float(vm: &mut Vm, args: &[JValue]) -> R {
    let (value, min) = (float_of(vm, args[0]), float_of(vm, args[1]));
    Ok(JValue::Float(if value < min { min } else { value }))
}
fn coerce_at_most_float(vm: &mut Vm, args: &[JValue]) -> R {
    let (value, max) = (float_of(vm, args[0]), float_of(vm, args[1]));
    Ok(JValue::Float(if value > max { max } else { value }))
}
fn coerce_in_float(vm: &mut Vm, args: &[JValue]) -> R {
    let (value, min, max) = (
        float_of(vm, args[0]),
        float_of(vm, args[1]),
        float_of(vm, args[2]),
    );
    if min > max {
        return Err(iae(vm, "Cannot coerce value to an empty range: maximum is less than minimum."));
    }
    Ok(JValue::Float(if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }))
}
fn coerce_at_most_long(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Long(long_of(vm, args[0]).min(long_of(vm, args[1]))))
}
fn coerce_in_long(vm: &mut Vm, args: &[JValue]) -> R {
    let value = long_of(vm, args[0]);
    let (min, max) = (long_of(vm, args[1]), long_of(vm, args[2]));
    if min > max {
        return Err(iae(
            vm,
            format!("Cannot coerce value to an empty range: maximum {max} is less than minimum {min}."),
        ));
    }
    Ok(JValue::Long(value.max(min).min(max)))
}
fn coerce_at_least_double(vm: &mut Vm, args: &[JValue]) -> R {
    let (value, min) = (double_of(vm, args[0]), double_of(vm, args[1]));
    Ok(JValue::Double(if value < min { min } else { value }))
}
fn coerce_at_most_double(vm: &mut Vm, args: &[JValue]) -> R {
    let (value, max) = (double_of(vm, args[0]), double_of(vm, args[1]));
    Ok(JValue::Double(if value > max { max } else { value }))
}
fn coerce_at_least_comparable(vm: &mut Vm, args: &[JValue]) -> R {
    if java_cmp(vm, args[0], args[1])? == Ordering::Less {
        Ok(args[1])
    } else {
        Ok(args[0])
    }
}
fn coerce_at_most_comparable(vm: &mut Vm, args: &[JValue]) -> R {
    if java_cmp(vm, args[0], args[1])? == Ordering::Greater {
        Ok(args[1])
    } else {
        Ok(args[0])
    }
}
fn coerce_in_double(vm: &mut Vm, args: &[JValue]) -> R {
    let (value, min, max) = (
        double_of(vm, args[0]),
        double_of(vm, args[1]),
        double_of(vm, args[2]),
    );
    if min > max {
        return Err(iae(vm, "Cannot coerce value to an empty range."));
    }
    Ok(JValue::Double(if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }))
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Lkotlin/ranges/IntProgression;", "iterator", "()Ljava/util/Iterator;", true, range_iterator),
    ne!("Lkotlin/ranges/IntProgression;", "iterator", "()Lkotlin/collections/IntIterator;", true, range_iterator),
    ne!("Lkotlin/ranges/CharRange;", "iterator", "()Ljava/util/Iterator;", true, range_iterator),
    ne!("Lkotlin/ranges/CharRange;", "iterator", "()Lkotlin/collections/CharIterator;", true, range_iterator),
    ne!("Lkotlin/ranges/LongRange;", "iterator", "()Ljava/util/Iterator;", true, range_iterator),
    ne!("Lkotlin/ranges/LongRange;", "iterator", "()Lkotlin/collections/LongIterator;", true, range_iterator),
    ne!("Lkotlin/collections/IntIterator;", "next", "()Ljava/lang/Object;", true, range_iterator_next_boxed),
    ne!("Lkotlin/collections/CharIterator;", "next", "()Ljava/lang/Object;", true, range_iterator_next_boxed),
    ne!("Lkotlin/collections/CharIterator;", "hasNext", "()Z", true, range_iterator_has_next),
    ne!("Lkotlin/collections/LongIterator;", "next", "()Ljava/lang/Object;", true, range_iterator_next_boxed),
    ne!("Lkotlin/collections/LongIterator;", "nextLong", "()J", true, range_iterator_next),
    ne!("Lkotlin/collections/LongIterator;", "hasNext", "()Z", true, range_iterator_has_next),
    ne!("Lkotlin/ranges/RangesKt;", "coerceAtLeast", "(FF)F", false, coerce_at_least_float),
    ne!("Lkotlin/ranges/RangesKt;", "coerceAtMost", "(FF)F", false, coerce_at_most_float),
    ne!("Lkotlin/ranges/RangesKt;", "coerceIn", "(FFF)F", false, coerce_in_float),
    ne!("Lkotlin/ranges/RangesKt;", "coerceAtLeast", "(DD)D", false, coerce_at_least_double),
    ne!("Lkotlin/ranges/RangesKt;", "coerceAtMost", "(DD)D", false, coerce_at_most_double),
    ne!("Lkotlin/ranges/RangesKt;", "coerceIn", "(DDD)D", false, coerce_in_double),
    ne!("Lkotlin/ranges/RangesKt;", "coerceAtMost", "(JJ)J", false, coerce_at_most_long),
    ne!("Lkotlin/ranges/RangesKt;", "coerceIn", "(JJJ)J", false, coerce_in_long),
    ne!("Lkotlin/ranges/RangesKt;", "coerceAtLeast", "(Ljava/lang/Comparable;Ljava/lang/Comparable;)Ljava/lang/Comparable;", false, coerce_at_least_comparable),
    ne!("Lkotlin/ranges/RangesKt;", "coerceAtMost", "(Ljava/lang/Comparable;Ljava/lang/Comparable;)Ljava/lang/Comparable;", false, coerce_at_most_comparable),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "coerceIn",
        "(III)I",
        false,
        coerce_in
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "coerceIn",
        "(ILkotlin/ranges/ClosedRange;)I",
        false,
        coerce_in_closed_range
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "coerceAtLeast",
        "(II)I",
        false,
        coerce_at_least
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "coerceAtLeast",
        "(JJ)J",
        false,
        coerce_at_least_long
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "coerceAtMost",
        "(II)I",
        false,
        coerce_at_most
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "downTo",
        "(II)Lkotlin/ranges/IntProgression;",
        false,
        rangeskt_down_to
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "step",
        "(Lkotlin/ranges/IntProgression;I)Lkotlin/ranges/IntProgression;",
        false,
        progression_step
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "reversed",
        "(Lkotlin/ranges/IntProgression;)Lkotlin/ranges/IntProgression;",
        false,
        progression_reversed
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "until",
        "(JJ)Lkotlin/ranges/LongRange;",
        false,
        rangeskt_until_long
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "random",
        "(Lkotlin/ranges/IntRange;Lkotlin/random/Random;)I",
        false,
        rangeskt_random
    ),
    ne!(
        "Lkotlin/ranges/IntProgression;",
        "getFirst",
        "()I",
        true,
        progression_get_first
    ),
    ne!(
        "Lkotlin/ranges/IntProgression;",
        "getLast",
        "()I",
        true,
        progression_get_last
    ),
    ne!(
        "Lkotlin/ranges/IntProgression;",
        "getStep",
        "()I",
        true,
        progression_get_step
    ),
    ne!(
        "Lkotlin/ranges/IntProgression;",
        "getStart",
        "()Ljava/lang/Comparable;",
        true,
        progression_get_start
    ),
    ne!(
        "Lkotlin/ranges/IntProgression;",
        "getEndInclusive",
        "()Ljava/lang/Comparable;",
        true,
        progression_get_end_inclusive
    ),
    ne!(
        "Lkotlin/ranges/CharRange;",
        "<init>",
        "(CC)V",
        true,
        char_range_init
    ),
    ne!(
        "Lkotlin/ranges/CharRange;",
        "getFirst",
        "()C",
        true,
        char_range_get_first
    ),
    ne!(
        "Lkotlin/ranges/CharRange;",
        "getLast",
        "()C",
        true,
        char_range_get_last
    ),
    ne!(
        "Lkotlin/ranges/LongRange;",
        "<init>",
        "(JJ)V",
        true,
        long_range_init
    ),
    ne!(
        "Lkotlin/ranges/LongRange;",
        "getFirst",
        "()J",
        true,
        long_range_get_first
    ),
    ne!(
        "Lkotlin/ranges/LongRange;",
        "getLast",
        "()J",
        true,
        long_range_get_last
    ),
    ne!(
        "Lkotlin/internal/ProgressionUtilKt;",
        "getProgressionLastElement",
        "(III)I",
        false,
        progression_last_element
    ),
    ne!(
        "Lkotlin/ranges/IntRange;",
        "<init>",
        "(II)V",
        true,
        int_range_init
    ),
    ne!(
        "Lkotlin/ranges/IntRange;",
        "getFirst",
        "()I",
        true,
        int_range_get_first
    ),
    ne!(
        "Lkotlin/ranges/IntRange;",
        "getLast",
        "()I",
        true,
        int_range_get_last
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "until",
        "(II)Lkotlin/ranges/IntRange;",
        false,
        rangeskt_until
    ),
    ne!(
        "Lkotlin/ranges/IntRange;",
        "iterator",
        "()Ljava/util/Iterator;",
        true,
        range_iterator
    ),
    ne!(
        "Lkotlin/ranges/IntRange;",
        "iterator",
        "()Lkotlin/collections/IntIterator;",
        true,
        range_iterator
    ),
    ne!(
        "Lkotlin/collections/IntIterator;",
        "<init>",
        "()V",
        true,
        int_iterator_init
    ),
    ne!(
        "Lkotlin/collections/IntIterator;",
        "nextInt",
        "()I",
        true,
        range_iterator_next
    ),
    ne!(
        "Lkotlin/collections/IntIterator;",
        "hasNext",
        "()Z",
        true,
        range_iterator_has_next
    ),
    ne!(
        "Lkotlin/collections/CharIterator;",
        "nextChar",
        "()C",
        true,
        range_iterator_next
    ),
    // wasm: Kotlin 1.9+ `..<` (`rangeUntil`) and `OpenEndRange` / `ComparableOpenEndRange`
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "rangeUntil",
        "(Ljava/lang/Comparable;Ljava/lang/Comparable;)Lkotlin/ranges/OpenEndRange;",
        false,
        rangeskt_range_until_comparable
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "rangeUntil",
        "(II)Lkotlin/ranges/IntRange;",
        false,
        rangeskt_until
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "rangeUntil",
        "(JJ)Lkotlin/ranges/LongRange;",
        false,
        rangeskt_until_long
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "rangeUntil",
        "(CC)Lkotlin/ranges/CharRange;",
        false,
        rangeskt_until_char
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "until",
        "(CC)Lkotlin/ranges/CharRange;",
        false,
        rangeskt_until_char
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "rangeUntil",
        "(FF)Lkotlin/ranges/OpenEndRange;",
        false,
        rangeskt_range_until_float
    ),
    ne!(
        "Lkotlin/ranges/RangesKt;",
        "rangeUntil",
        "(DD)Lkotlin/ranges/OpenEndRange;",
        false,
        rangeskt_range_until_double
    ),
    ne!(
        "Lkotlin/ranges/ComparableOpenEndRange;",
        "getStart",
        "()Ljava/lang/Comparable;",
        true,
        open_end_range_get_start
    ),
    ne!(
        "Lkotlin/ranges/ComparableOpenEndRange;",
        "getEndExclusive",
        "()Ljava/lang/Comparable;",
        true,
        open_end_range_get_end_exclusive
    ),
    ne!(
        "Lkotlin/ranges/ComparableOpenEndRange;",
        "contains",
        "(Ljava/lang/Comparable;)Z",
        true,
        open_end_range_contains
    ),
    ne!(
        "Lkotlin/ranges/ComparableOpenEndRange;",
        "isEmpty",
        "()Z",
        true,
        open_end_range_is_empty
    ),
    ne!(
        "Lkotlin/ranges/OpenEndRange;",
        "getStart",
        "()Ljava/lang/Comparable;",
        true,
        open_end_range_get_start
    ),
    ne!(
        "Lkotlin/ranges/OpenEndRange;",
        "getEndExclusive",
        "()Ljava/lang/Comparable;",
        true,
        open_end_range_get_end_exclusive
    ),
    ne!(
        "Lkotlin/ranges/OpenEndRange;",
        "contains",
        "(Ljava/lang/Comparable;)Z",
        true,
        open_end_range_contains
    ),
    ne!(
        "Lkotlin/ranges/OpenEndRange;",
        "isEmpty",
        "()Z",
        true,
        open_end_range_is_empty
    ),
    ne!(
        "Lkotlin/ranges/IntRange;",
        "contains",
        "(I)Z",
        true,
        open_end_range_contains
    ),
    ne!(
        "Lkotlin/ranges/IntRange;",
        "contains",
        "(Ljava/lang/Comparable;)Z",
        true,
        open_end_range_contains
    ),
    ne!(
        "Lkotlin/ranges/IntRange;",
        "isEmpty",
        "()Z",
        true,
        open_end_range_is_empty
    ),
    ne!(
        "Lkotlin/ranges/IntRange;",
        "getStart",
        "()Ljava/lang/Integer;",
        true,
        open_end_range_get_start
    ),
    ne!(
        "Lkotlin/ranges/IntRange;",
        "getStart",
        "()Ljava/lang/Comparable;",
        true,
        open_end_range_get_start
    ),
    ne!(
        "Lkotlin/ranges/IntRange;",
        "getEndInclusive",
        "()Ljava/lang/Integer;",
        true,
        progression_get_end_inclusive
    ),
    ne!(
        "Lkotlin/ranges/IntRange;",
        "getEndExclusive",
        "()Ljava/lang/Comparable;",
        true,
        open_end_range_get_end_exclusive
    ),
    ne!(
        "Lkotlin/ranges/IntRange;",
        "getEndExclusive",
        "()Ljava/lang/Integer;",
        true,
        open_end_range_get_end_exclusive
    ),
    ne!(
        "Lkotlin/ranges/LongRange;",
        "contains",
        "(J)Z",
        true,
        open_end_range_contains
    ),
    ne!(
        "Lkotlin/ranges/LongRange;",
        "contains",
        "(Ljava/lang/Comparable;)Z",
        true,
        open_end_range_contains
    ),
    ne!(
        "Lkotlin/ranges/LongRange;",
        "isEmpty",
        "()Z",
        true,
        open_end_range_is_empty
    ),
    ne!(
        "Lkotlin/ranges/LongRange;",
        "getStart",
        "()Ljava/lang/Comparable;",
        true,
        open_end_range_get_start
    ),
    ne!(
        "Lkotlin/ranges/LongRange;",
        "getStart",
        "()Ljava/lang/Long;",
        true,
        open_end_range_get_start
    ),
    ne!(
        "Lkotlin/ranges/LongRange;",
        "getEndInclusive",
        "()Ljava/lang/Comparable;",
        true,
        long_range_get_end_inclusive
    ),
    ne!(
        "Lkotlin/ranges/LongRange;",
        "getEndInclusive",
        "()Ljava/lang/Long;",
        true,
        long_range_get_end_inclusive
    ),
    ne!(
        "Lkotlin/ranges/LongRange;",
        "getEndExclusive",
        "()Ljava/lang/Comparable;",
        true,
        open_end_range_get_end_exclusive
    ),
    ne!(
        "Lkotlin/ranges/LongRange;",
        "getEndExclusive",
        "()Ljava/lang/Long;",
        true,
        open_end_range_get_end_exclusive
    ),
    ne!(
        "Lkotlin/ranges/CharRange;",
        "contains",
        "(C)Z",
        true,
        open_end_range_contains
    ),
    ne!(
        "Lkotlin/ranges/CharRange;",
        "contains",
        "(Ljava/lang/Comparable;)Z",
        true,
        open_end_range_contains
    ),
    ne!(
        "Lkotlin/ranges/CharRange;",
        "isEmpty",
        "()Z",
        true,
        open_end_range_is_empty
    ),
    ne!(
        "Lkotlin/ranges/CharRange;",
        "getStart",
        "()Ljava/lang/Comparable;",
        true,
        open_end_range_get_start
    ),
    ne!(
        "Lkotlin/ranges/CharRange;",
        "getStart",
        "()Ljava/lang/Character;",
        true,
        open_end_range_get_start
    ),
    ne!(
        "Lkotlin/ranges/CharRange;",
        "getEndInclusive",
        "()Ljava/lang/Comparable;",
        true,
        char_range_get_end_inclusive
    ),
    ne!(
        "Lkotlin/ranges/CharRange;",
        "getEndInclusive",
        "()Ljava/lang/Character;",
        true,
        char_range_get_end_inclusive
    ),
    ne!(
        "Lkotlin/ranges/CharRange;",
        "getEndExclusive",
        "()Ljava/lang/Comparable;",
        true,
        open_end_range_get_end_exclusive
    ),
    ne!(
        "Lkotlin/ranges/CharRange;",
        "getEndExclusive",
        "()Ljava/lang/Character;",
        true,
        open_end_range_get_end_exclusive
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn drain(range: &str, native: Native) -> Vec<String> {
        let mut vm = Vm::new(Vec::new(), Box::new(Vec::new())).unwrap();
        let range = vm.alloc_native(range, native).unwrap();
        let iterator = vm
            .invoke_virtual(range, "iterator", "()Ljava/util/Iterator;")
            .unwrap();
        let mut out = Vec::new();
        while vm.invoke_virtual(iterator, "hasNext", "()Z").unwrap() == JValue::Int(1) {
            let value = vm
                .invoke_virtual(iterator, "next", "()Ljava/lang/Object;")
                .unwrap();
            out.push(to_string_of(&mut vm, value).unwrap_or_else(|_| panic!("toString")));
        }
        out
    }

    #[test]
    fn ranges_iterate_boxed_values() {
        const INTS: &str = "Lkotlin/ranges/IntRange;";
        const STEPS: &str = "Lkotlin/ranges/IntProgression;";
        const CHARS: &str = "Lkotlin/ranges/CharRange;";
        const LONGS: &str = "Lkotlin/ranges/LongRange;";
        assert_eq!(drain(INTS, Native::IntRange(1, 3)), ["1", "2", "3"]);
        assert_eq!(drain(INTS, Native::IntRange(1, 0)), Vec::<String>::new());
        assert_eq!(drain(INTS, Native::IntRange(i32::MAX, i32::MAX)).len(), 1);
        assert_eq!(drain(STEPS, Native::IntProgression(5, 1, -2)), ["5", "3", "1"]);
        assert_eq!(drain(CHARS, Native::CharRange(97, 99)), ["a", "b", "c"]);
        assert_eq!(drain(LONGS, Native::LongRange(0, 1)), ["0", "1"]);
    }
}
