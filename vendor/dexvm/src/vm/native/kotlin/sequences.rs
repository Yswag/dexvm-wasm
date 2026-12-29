//! Kotlin sequence bridge registrations.
use crate::vm::native::*;
use crate::vm::object::{SeqOp, SeqSource};

use super::collections::collections_join_to_string_default;

const SEQ_CLASS: &str = "Lkotlin/sequences/Sequence;";

pub(super) fn sequence_as_sequence(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[0])?;
    alloc(vm, SEQ_CLASS, Native::List(values))
}

fn seq_alloc(vm: &mut Vm, items: Vec<JValue>) -> R {
    alloc(vm, SEQ_CLASS, Native::List(items))
}

fn lazy_seq(vm: &mut Vm, source: SeqSource) -> R {
    alloc(vm, SEQ_CLASS, Native::LazySequence(source))
}

/// `SequencesKt.sequence(block)`. The block runs only as far as the next
/// `yield`, so endless builders work.
pub(super) fn sequences_sequence(vm: &mut Vm, args: &[JValue]) -> R {
    lazy_seq(vm, SeqSource::Block { block: args[0] })
}

/// Hands `value` or the elements of `nested` to the consumer and suspends.
fn scope_suspend(
    vm: &mut Vm,
    scope: JValue,
    new_value: JValue,
    new_nested: JValue,
    new_continuation: JValue,
) -> R {
    let Some(Native::SequenceScope {
        value,
        nested,
        continuation,
    }) = payload_mut(vm, scope)
    else {
        return Err(npe(vm));
    };
    *value = new_value;
    *nested = new_nested;
    *continuation = new_continuation;
    Ok(vm.coroutine_suspended_token())
}

pub(super) fn sequence_scope_yield(vm: &mut Vm, args: &[JValue]) -> R {
    scope_suspend(vm, args[0], args[1], JValue::Null, args[2])
}

pub(super) fn sequence_scope_yield_all(vm: &mut Vm, args: &[JValue]) -> R {
    let source = args[1];
    let iterator = if matches!(payload(vm, source), Some(Native::Iter(_) | Native::SeqIter { .. })) {
        source
    } else {
        let iterable = vm
            .ensure_class_by_desc("Ljava/util/Iterator;")
            .map_err(nat_fatal)?;
        let class = obj_class(vm, source.as_obj());
        if vm.is_assignable(class, iterable).map_err(nat_fatal)? {
            source
        } else {
            inv_virt(vm, source, "iterator", "()Ljava/util/Iterator;", &[])?
        }
    };
    scope_suspend(vm, args[0], JValue::Null, iterator, args[2])
}

fn block_next(vm: &mut Vm, block: JValue, scope: JValue) -> Result<Option<JValue>, NatErr> {
    loop {
        let Some(Native::SequenceScope {
            nested,
            continuation,
            ..
        }) = payload(vm, scope)
        else {
            return Err(npe(vm));
        };
        let (nested, continuation) = (*nested, *continuation);
        if !nested.is_null_ref() {
            let more = inv_virt(vm, nested, "hasNext", "()Z", &[])?;
            if int_of(vm, more) != 0 {
                return inv_virt(vm, nested, "next", "()Ljava/lang/Object;", &[]).map(Some);
            }
        }
        let result = if continuation.is_null_ref() {
            let sig = "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;";
            inv_virt(vm, block, "invoke", sig, &[scope, JValue::Null])?
        } else {
            crate::vm::native::kotlinx::coroutines::resume_continuation_chain(vm, continuation)
                .map_err(nat_fatal)?
        };
        if !vm.is_coroutine_suspended(result) {
            return Ok(None);
        }
        if let Some(Native::SequenceScope { value, nested, .. }) = payload(vm, scope) {
            if nested.is_null_ref() {
                return Ok(Some(*value));
            }
        }
    }
}

fn lazy_op(vm: &mut Vm, upstream: JValue, op: SeqOp) -> R {
    lazy_seq(vm, SeqSource::Upstream { upstream, op })
}

/// Pull-based iterator over a (possibly lazy) Sequence payload. Each
/// consumption creates a fresh cursor, so a lazy sequence can be iterated
/// repeatedly.
#[derive(Debug, Clone)]
pub(crate) enum SeqIter {
    Items {
        items: Vec<JValue>,
        idx: usize,
    },
    Seed {
        current: JValue,
        next: JValue,
        first_pending: bool,
        done: bool,
    },
    Generator {
        next: JValue,
        done: bool,
    },
    Block {
        block: JValue,
        scope: JValue,
        done: bool,
    },
    Guest {
        iterator: JValue,
    },
    Map {
        up: Box<SeqIter>,
        f: JValue,
    },
    MapIndexed {
        up: Box<SeqIter>,
        f: JValue,
        idx: i32,
    },
    MapNotNull {
        up: Box<SeqIter>,
        f: JValue,
    },
    Filter {
        up: Box<SeqIter>,
        f: JValue,
    },
    FilterNot {
        up: Box<SeqIter>,
        f: JValue,
    },
    FilterNotNull {
        up: Box<SeqIter>,
    },
    Take {
        up: Box<SeqIter>,
        left: usize,
    },
    Drop {
        up: Box<SeqIter>,
        skip: usize,
    },
    TakeWhile {
        up: Box<SeqIter>,
        f: JValue,
        done: bool,
    },
}

impl SeqIter {
    /// Object ids stored in the cursor, for GC/tracing.
    pub(crate) fn collect_object_ids(&self, out: &mut Vec<u32>) {
        let mut vals = Vec::new();
        self.collect_values(&mut vals);
        for v in vals {
            if let JValue::Obj(id) = v {
                out.push(id);
            }
        }
    }

    /// Every JValue stored in the cursor, for GC/tracing.
    fn collect_values(&self, out: &mut Vec<JValue>) {
        match self {
            SeqIter::Items { items, .. } => out.extend(items.iter().copied()),
            SeqIter::Seed { current, next, .. } => {
                out.push(*current);
                out.push(*next);
            }
            SeqIter::Generator { next, .. } => out.push(*next),
            SeqIter::Block { block, scope, .. } => out.extend([*block, *scope]),
            SeqIter::Guest { iterator } => out.push(*iterator),
            SeqIter::Map { up, f }
            | SeqIter::MapIndexed { up, f, .. }
            | SeqIter::MapNotNull { up, f }
            | SeqIter::Filter { up, f }
            | SeqIter::FilterNot { up, f } => {
                up.collect_values(out);
                out.push(*f);
            }
            SeqIter::FilterNotNull { up }
            | SeqIter::Take { up, .. }
            | SeqIter::Drop { up, .. } => up.collect_values(out),
            SeqIter::TakeWhile { up, f, .. } => {
                up.collect_values(out);
                out.push(*f);
            }
        }
    }

    fn next(&mut self, vm: &mut Vm) -> Result<Option<JValue>, NatErr> {
        match self {
            SeqIter::Items { items, idx } => {
                if *idx >= items.len() {
                    return Ok(None);
                }
                let v = items[*idx];
                *idx += 1;
                Ok(Some(v))
            }
            SeqIter::Seed {
                current,
                next,
                first_pending,
                done,
            } => {
                if *done {
                    return Ok(None);
                }
                if *first_pending {
                    *first_pending = false;
                    if current.is_null_ref() {
                        *done = true;
                        return Ok(None);
                    }
                    return Ok(Some(*current));
                }
                let f = *next;
                let arg = *current;
                let v = inv_virt(
                    vm,
                    f,
                    "invoke",
                    "(Ljava/lang/Object;)Ljava/lang/Object;",
                    &[arg],
                )?;
                if v.is_null_ref() {
                    *done = true;
                    return Ok(None);
                }
                *current = v;
                Ok(Some(v))
            }
            SeqIter::Generator { next, done } => {
                if *done {
                    return Ok(None);
                }
                let f = *next;
                let v = inv_virt(vm, f, "invoke", "()Ljava/lang/Object;", &[])?;
                if v.is_null_ref() {
                    *done = true;
                    return Ok(None);
                }
                Ok(Some(v))
            }
            SeqIter::Guest { iterator } => {
                let iterator = *iterator;
                let more = inv_virt(vm, iterator, "hasNext", "()Z", &[])?;
                if int_of(vm, more) == 0 {
                    return Ok(None);
                }
                inv_virt(vm, iterator, "next", "()Ljava/lang/Object;", &[]).map(Some)
            }
            SeqIter::Block { block, scope, done } => {
                if *done {
                    return Ok(None);
                }
                let next = block_next(vm, *block, *scope)?;
                *done = next.is_none();
                Ok(next)
            }
            SeqIter::Map { up, f } => {
                let f = *f;
                let Some(v) = up.next(vm)? else {
                    return Ok(None);
                };
                let mapped = inv_virt(
                    vm,
                    f,
                    "invoke",
                    "(Ljava/lang/Object;)Ljava/lang/Object;",
                    &[v],
                )?;
                Ok(Some(mapped))
            }
            SeqIter::MapIndexed { up, f, idx } => {
                let f = *f;
                let Some(v) = up.next(vm)? else {
                    return Ok(None);
                };
                let current_idx = *idx;
                *idx = current_idx.wrapping_add(1);
                let idx_box = boxed(vm, "Ljava/lang/Integer;", Native::IntBox(current_idx))?;
                let mapped = inv_virt(
                    vm,
                    f,
                    "invoke",
                    "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                    &[idx_box, v],
                )?;
                Ok(Some(mapped))
            }
            SeqIter::MapNotNull { up, f } => {
                let f = *f;
                loop {
                    let Some(v) = up.next(vm)? else {
                        return Ok(None);
                    };
                    let mapped = inv_virt(
                        vm,
                        f,
                        "invoke",
                        "(Ljava/lang/Object;)Ljava/lang/Object;",
                        &[v],
                    )?;
                    if !mapped.is_null_ref() {
                        return Ok(Some(mapped));
                    }
                }
            }
            SeqIter::Filter { up, f } => {
                let f = *f;
                loop {
                    let Some(v) = up.next(vm)? else {
                        return Ok(None);
                    };
                    let keep = inv_virt(
                        vm,
                        f,
                        "invoke",
                        "(Ljava/lang/Object;)Ljava/lang/Object;",
                        &[v],
                    )?;
                    if int_of(vm, keep) != 0 {
                        return Ok(Some(v));
                    }
                }
            }
            SeqIter::FilterNot { up, f } => {
                let f = *f;
                loop {
                    let Some(v) = up.next(vm)? else {
                        return Ok(None);
                    };
                    let keep = inv_virt(
                        vm,
                        f,
                        "invoke",
                        "(Ljava/lang/Object;)Ljava/lang/Object;",
                        &[v],
                    )?;
                    if int_of(vm, keep) == 0 {
                        return Ok(Some(v));
                    }
                }
            }
            SeqIter::FilterNotNull { up } => loop {
                let Some(v) = up.next(vm)? else {
                    return Ok(None);
                };
                if !v.is_null_ref() {
                    return Ok(Some(v));
                }
            },
            SeqIter::Take { up, left } => {
                let rem = *left;
                if rem == 0 {
                    return Ok(None);
                }
                *left = rem - 1;
                up.next(vm)
            }
            SeqIter::Drop { up, skip } => {
                let mut remaining = *skip;
                while remaining > 0 {
                    remaining -= 1;
                    if up.next(vm)?.is_none() {
                        *skip = 0;
                        return Ok(None);
                    }
                }
                *skip = 0;
                up.next(vm)
            }
            SeqIter::TakeWhile { up, f, done } => {
                if *done {
                    return Ok(None);
                }
                let f = *f;
                let Some(v) = up.next(vm)? else {
                    *done = true;
                    return Ok(None);
                };
                let keep = inv_virt(
                    vm,
                    f,
                    "invoke",
                    "(Ljava/lang/Object;)Ljava/lang/Object;",
                    &[v],
                )?;
                if int_of(vm, keep) == 0 {
                    *done = true;
                    return Ok(None);
                }
                Ok(Some(v))
            }
        }
    }
}

fn make_seq_iter(vm: &mut Vm, seq: JValue) -> Result<SeqIter, NatErr> {
    if let Some(Native::List(items)) = payload(vm, seq) {
        return Ok(SeqIter::Items {
            items: items.clone(),
            idx: 0,
        });
    }
    let lazy = match payload(vm, seq) {
        Some(Native::LazySequence(src)) => Some(src.clone()),
        _ => None,
    };
    let Some(src) = lazy else {
        if payload(vm, seq).is_none() && !seq.is_null_ref() {
            let iterator = inv_virt(vm, seq, "iterator", "()Ljava/util/Iterator;", &[])?;
            return Ok(SeqIter::Guest { iterator });
        }
        let items = coll_elems(vm, seq)?;
        return Ok(SeqIter::Items { items, idx: 0 });
    };
    match src {
        SeqSource::Seed { seed, next } => Ok(SeqIter::Seed {
            current: seed,
            next,
            first_pending: true,
            done: false,
        }),
        SeqSource::Generator { next } => Ok(SeqIter::Generator { next, done: false }),
        SeqSource::Block { block } => {
            let scope = Native::SequenceScope {
                value: JValue::Null,
                nested: JValue::Null,
                continuation: JValue::Null,
            };
            let scope = alloc(vm, "Lkotlin/sequences/SequenceScope;", scope)?;
            Ok(SeqIter::Block {
                block,
                scope,
                done: false,
            })
        }
        SeqSource::Upstream { upstream, op } => {
            let up = Box::new(make_seq_iter(vm, upstream)?);
            Ok(match op {
                SeqOp::Map(f) => SeqIter::Map { up, f },
                SeqOp::MapIndexed(f) => SeqIter::MapIndexed { up, f, idx: 0 },
                SeqOp::MapNotNull(f) => SeqIter::MapNotNull { up, f },
                SeqOp::Filter(f) => SeqIter::Filter { up, f },
                SeqOp::FilterNot(f) => SeqIter::FilterNot { up, f },
                SeqOp::FilterNotNull => SeqIter::FilterNotNull { up },
                SeqOp::Take(n) => SeqIter::Take { up, left: n },
                SeqOp::Drop(n) => SeqIter::Drop { up, skip: n },
                SeqOp::TakeWhile(f) => SeqIter::TakeWhile {
                    up,
                    f,
                    done: false,
                },
            })
        }
    }
}

fn seq_to_vec(vm: &mut Vm, seq: JValue) -> Result<Vec<JValue>, NatErr> {
    if let Some(Native::List(items)) = payload(vm, seq) {
        return Ok(items.clone());
    }
    let mut iter = make_seq_iter(vm, seq)?;
    let mut out = Vec::new();
    while let Some(v) = iter.next(vm)? {
        out.push(v);
    }
    Ok(out)
}

pub(super) fn sequence_to_list(vm: &mut Vm, args: &[JValue]) -> R {
    let values = seq_to_vec(vm, args[0])?;
    list_alloc(vm, values)
}
fn sequence_map(vm: &mut Vm, args: &[JValue]) -> R {
    lazy_op(vm, args[0], SeqOp::Map(args[1]))
}
fn sequence_filter(vm: &mut Vm, args: &[JValue]) -> R {
    lazy_op(vm, args[0], SeqOp::Filter(args[1]))
}
// wasm: Kotlin Function2<Int, T, R> erases to invoke(Object, Object)Object with boxed Integer.
fn sequence_map_indexed(vm: &mut Vm, args: &[JValue]) -> R {
    lazy_op(vm, args[0], SeqOp::MapIndexed(args[1]))
}
fn sequence_map_not_null(vm: &mut Vm, args: &[JValue]) -> R {
    lazy_op(vm, args[0], SeqOp::MapNotNull(args[1]))
}

fn sequence_filter_not(vm: &mut Vm, args: &[JValue]) -> R {
    lazy_op(vm, args[0], SeqOp::FilterNot(args[1]))
}
fn sequence_filter_not_null(vm: &mut Vm, args: &[JValue]) -> R {
    lazy_op(vm, args[0], SeqOp::FilterNotNull)
}
fn sequence_distinct(vm: &mut Vm, args: &[JValue]) -> R {
    let mut out: Vec<JValue> = Vec::new();
    for value in seq_to_vec(vm, args[0])? {
        let mut found = false;
        for existing in &out {
            if java_equals(vm, *existing, value)? {
                found = true;
                break;
            }
        }
        if !found {
            out.push(value);
        }
    }
    seq_alloc(vm, out)
}
fn sequence_distinct_by(vm: &mut Vm, args: &[JValue]) -> R {
    let values = seq_to_vec(vm, args[0])?;
    let f = args[1];
    let mut keys: Vec<JValue> = Vec::new();
    let mut out = Vec::new();
    for value in values {
        let key = inv_virt(
            vm,
            f,
            "invoke",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            &[value],
        )?;
        let mut found = false;
        for existing in &keys {
            if java_equals(vm, *existing, key)? {
                found = true;
                break;
            }
        }
        if !found {
            keys.push(key);
            out.push(value);
        }
    }
    seq_alloc(vm, out)
}
fn sequence_sorted_with(vm: &mut Vm, args: &[JValue]) -> R {
    let mut values = seq_to_vec(vm, args[0])?;
    sort_with(vm, &mut values, args[1])?;
    seq_alloc(vm, values)
}
fn sequence_take(vm: &mut Vm, args: &[JValue]) -> R {
    let n = int_of(vm, args[1]).max(0) as usize;
    lazy_op(vm, args[0], SeqOp::Take(n))
}
fn sequence_drop(vm: &mut Vm, args: &[JValue]) -> R {
    let n = int_of(vm, args[1]).max(0) as usize;
    lazy_op(vm, args[0], SeqOp::Drop(n))
}
fn sequence_take_while(vm: &mut Vm, args: &[JValue]) -> R {
    lazy_op(vm, args[0], SeqOp::TakeWhile(args[1]))
}
fn sequence_flatten(vm: &mut Vm, args: &[JValue]) -> R {
    let mut out = Vec::new();
    for value in seq_to_vec(vm, args[0])? {
        out.extend(seq_to_vec(vm, value)?);
    }
    seq_alloc(vm, out)
}
fn sequence_flat_map_iterable(vm: &mut Vm, args: &[JValue]) -> R {
    let values = seq_to_vec(vm, args[0])?;
    let f = args[1];
    let mut out = Vec::new();
    for value in values {
        let mapped = inv_virt(
            vm,
            f,
            "invoke",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            &[value],
        )?;
        let is_lazy = matches!(payload(vm, mapped), Some(Native::LazySequence(_)));
        let inner = if is_lazy {
            seq_to_vec(vm, mapped)?
        } else {
            coll_elems(vm, mapped)?
        };
        out.extend(inner);
    }
    seq_alloc(vm, out)
}
fn sequence_zip(vm: &mut Vm, args: &[JValue]) -> R {
    let a = seq_to_vec(vm, args[0])?;
    let b = seq_to_vec(vm, args[1])?;
    let mut out = Vec::with_capacity(a.len().min(b.len()));
    for (x, y) in a.into_iter().zip(b) {
        out.push(alloc(vm, "Lkotlin/Pair;", Native::Pair(x, y))?);
    }
    seq_alloc(vm, out)
}
fn sequence_zip_transform(vm: &mut Vm, args: &[JValue]) -> R {
    let a = seq_to_vec(vm, args[0])?;
    let b = seq_to_vec(vm, args[1])?;
    let f = args[2];
    let mut out = Vec::with_capacity(a.len().min(b.len()));
    for (x, y) in a.into_iter().zip(b) {
        out.push(inv_virt(
            vm,
            f,
            "invoke",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            &[x, y],
        )?);
    }
    seq_alloc(vm, out)
}
fn sequence_sequence_of(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[0])?;
    seq_alloc(vm, values)
}
fn sequence_empty(vm: &mut Vm, _args: &[JValue]) -> R {
    seq_alloc(vm, Vec::new())
}
fn sequence_as_iterable(vm: &mut Vm, args: &[JValue]) -> R {
    let is_lazy = matches!(payload(vm, args[0]), Some(Native::LazySequence(_)));
    if is_lazy {
        let values = seq_to_vec(vm, args[0])?;
        return seq_alloc(vm, values);
    }
    Ok(args[0])
}
fn sequence_count(vm: &mut Vm, args: &[JValue]) -> R {
    let mut iter = make_seq_iter(vm, args[0])?;
    let mut count = 0i32;
    while iter.next(vm)?.is_some() {
        count = count.wrapping_add(1);
    }
    Ok(JValue::Int(count))
}
fn sequence_element_at(vm: &mut Vm, args: &[JValue]) -> R {
    let idx = int_of(vm, args[1]);
    if idx < 0 {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IndexOutOfBoundsException;",
            format!("index {idx}"),
        )));
    }
    let mut iter = make_seq_iter(vm, args[0])?;
    let mut i = 0i32;
    while let Some(v) = iter.next(vm)? {
        if i == idx {
            return Ok(v);
        }
        i += 1;
    }
    Err(NatErr::Throw(vm.throwable_of(
        "Ljava/lang/IndexOutOfBoundsException;",
        format!("index {idx}"),
    )))
}
fn sequence_first_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::List(items)) = payload(vm, args[0]) {
        return Ok(items.first().copied().unwrap_or(JValue::Null));
    }
    let mut iter = make_seq_iter(vm, args[0])?;
    Ok(iter.next(vm)?.unwrap_or(JValue::Null))
}
fn sequence_last_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::List(items)) = payload(vm, args[0]) {
        return Ok(items.last().copied().unwrap_or(JValue::Null));
    }
    let mut iter = make_seq_iter(vm, args[0])?;
    let mut last = JValue::Null;
    while let Some(v) = iter.next(vm)? {
        last = v;
    }
    Ok(last)
}
fn sequence_first(vm: &mut Vm, args: &[JValue]) -> R {
    let from_list = match payload(vm, args[0]) {
        Some(Native::List(items)) => Some(items.first().copied()),
        _ => None,
    };
    if let Some(item) = from_list {
        return match item {
            Some(v) => Ok(v),
            None => Err(no_such_elem(vm)),
        };
    }
    let mut iter = make_seq_iter(vm, args[0])?;
    let first = iter.next(vm)?;
    match first {
        Some(v) => Ok(v),
        None => Err(no_such_elem(vm)),
    }
}
fn sequence_last(vm: &mut Vm, args: &[JValue]) -> R {
    let from_list = match payload(vm, args[0]) {
        Some(Native::List(items)) => Some(items.last().copied()),
        _ => None,
    };
    if let Some(item) = from_list {
        return match item {
            Some(v) => Ok(v),
            None => Err(no_such_elem(vm)),
        };
    }
    let mut iter = make_seq_iter(vm, args[0])?;
    let mut last = None;
    while let Some(v) = iter.next(vm)? {
        last = Some(v);
    }
    match last {
        Some(v) => Ok(v),
        None => Err(no_such_elem(vm)),
    }
}
fn sequence_max_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let values = seq_to_vec(vm, args[0])?;
    let mut best: Option<JValue> = None;
    for value in values {
        best = Some(match best {
            None => value,
            Some(b) => match java_cmp(vm, b, value)? {
                Ordering::Less => value,
                _ => b,
            },
        });
    }
    Ok(best.unwrap_or(JValue::Null))
}
fn seq_unique(vm: &mut Vm, seq: JValue) -> Result<Vec<JValue>, NatErr> {
    let mut unique = Vec::new();
    for value in seq_to_vec(vm, seq)? {
        let mut found = false;
        for existing in &unique {
            if java_equals(vm, *existing, value)? {
                found = true;
                break;
            }
        }
        if !found {
            unique.push(value);
        }
    }
    Ok(unique)
}
fn sequence_to_set(vm: &mut Vm, args: &[JValue]) -> R {
    let values = seq_unique(vm, args[0])?;
    alloc(vm, "Ljava/util/HashSet;", Native::Set(values))
}
fn sequence_to_sorted_set(vm: &mut Vm, args: &[JValue]) -> R {
    let mut values = seq_unique(vm, args[0])?;
    sort_natural(vm, &mut values)?;
    alloc(vm, "Ljava/util/HashSet;", Native::Set(values))
}
fn sequence_join_to_string_default(vm: &mut Vm, args: &[JValue]) -> R {
    let items = seq_to_vec(vm, args[0])?;
    let list = list_alloc(vm, items)?;
    let mut tmp = args.to_vec();
    tmp[0] = list;
    collections_join_to_string_default(vm, &tmp)
}
fn sequence_to_collection(vm: &mut Vm, args: &[JValue]) -> R {
    let extra = seq_to_vec(vm, args[0])?;
    let Some(n) = payload_mut(vm, args[1]) else {
        return Err(npe(vm));
    };
    match n {
        Native::List(dst) | Native::Set(dst) => dst.extend(extra),
        _ => return Err(iae(vm, "not a mutable collection")),
    }
    Ok(args[1])
}
fn sequence_generate_with_seed(vm: &mut Vm, args: &[JValue]) -> R {
    let seed = args[0];
    let next = args[1];
    lazy_seq(vm, SeqSource::Seed { seed, next })
}
fn sequence_generate(vm: &mut Vm, args: &[JValue]) -> R {
    let next = args[0];
    lazy_seq(vm, SeqSource::Generator { next })
}

// wasm: `Sequence.iterator()` — a lazy cursor; only `next()` pulls from the
// sequence, so infinite `generateSequence` sources work with first/take/any.
fn sequence_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    let iter = make_seq_iter(vm, args[0])?;
    alloc(
        vm,
        "Ljava/util/Iterator;",
        Native::SeqIter {
            iter: Box::new(iter),
            peeked: None,
        },
    )
}

pub(crate) fn seq_guest_has_next(vm: &mut Vm, obj: JValue) -> Result<bool, NatErr> {
    let id = obj.as_obj();
    let Some(mut native) = vm.arena.objects.get_mut(id as usize).and_then(|o| o.native.take()) else {
        return Err(npe(vm));
    };
    let result = match &mut native {
        Native::SeqIter { iter, peeked } => {
            if peeked.is_none() {
                match iter.next(vm) {
                    Ok(value) => *peeked = Some(value),
                    Err(e) => {
                        vm.arena.objects[id as usize].native = Some(native);
                        return Err(e);
                    }
                }
            }
            Ok(peeked.as_ref().is_some_and(|p| p.is_some()))
        }
        _ => Err(npe(vm)),
    };
    vm.arena.objects[id as usize].native = Some(native);
    result
}

pub(crate) fn seq_guest_next(vm: &mut Vm, obj: JValue) -> Result<JValue, NatErr> {
    let id = obj.as_obj();
    // Take the cursor out so guest callbacks can re-enter the VM.
    let Some(mut native) = vm.arena.objects.get_mut(id as usize).and_then(|o| o.native.take()) else {
        return Err(npe(vm));
    };
    let result = match &mut native {
        Native::SeqIter { iter, peeked } => {
            let next = match peeked.take() {
                Some(value) => Some(value),
                None => match iter.next(vm) {
                    Ok(value) => Some(value),
                    Err(e) => {
                        vm.arena.objects[id as usize].native = Some(native);
                        return Err(e);
                    }
                },
            };
            match next {
                Some(Some(value)) => Ok(value),
                _ => Err(no_such_elem(vm)),
            }
        }
        _ => Err(npe(vm)),
    };
    vm.arena.objects[id as usize].native = Some(native);
    result
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Lkotlin/sequences/Sequence;",
        "iterator",
        "()Ljava/util/Iterator;",
        true,
        sequence_iterator
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "map",
        "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;",
        false,
        sequence_map
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "filter",
        "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;",
        false,
        sequence_filter
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "toList",
        "(Lkotlin/sequences/Sequence;)Ljava/util/List;",
        false,
        sequence_to_list
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "mapIndexed",
        "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function2;)Lkotlin/sequences/Sequence;",
        false,
        sequence_map_indexed
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "mapNotNull",
        "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;",
        false,
        sequence_map_not_null
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "filterNot",
        "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;",
        false,
        sequence_filter_not
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "filterNotNull",
        "(Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;",
        false,
        sequence_filter_not_null
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "distinct",
        "(Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;",
        false,
        sequence_distinct
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "distinctBy",
        "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;",
        false,
        sequence_distinct_by
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "sortedWith",
        "(Lkotlin/sequences/Sequence;Ljava/util/Comparator;)Lkotlin/sequences/Sequence;",
        false,
        sequence_sorted_with
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "take",
        "(Lkotlin/sequences/Sequence;I)Lkotlin/sequences/Sequence;",
        false,
        sequence_take
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "drop",
        "(Lkotlin/sequences/Sequence;I)Lkotlin/sequences/Sequence;",
        false,
        sequence_drop
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "takeWhile",
        "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;",
        false,
        sequence_take_while
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "flatten",
        "(Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;",
        false,
        sequence_flatten
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "flatMapIterable",
        "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;",
        false,
        sequence_flat_map_iterable
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "zip",
        "(Lkotlin/sequences/Sequence;Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;",
        false,
        sequence_zip
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "zip",
        "(Lkotlin/sequences/Sequence;Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function2;)Lkotlin/sequences/Sequence;",
        false,
        sequence_zip_transform
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "sequence",
        "(Lkotlin/jvm/functions/Function2;)Lkotlin/sequences/Sequence;",
        false,
        sequences_sequence
    ),
    ne!(
        "Lkotlin/sequences/SequenceScope;",
        "yield",
        "(Ljava/lang/Object;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
        true,
        sequence_scope_yield
    ),
    ne!(
        "Lkotlin/sequences/SequenceScope;",
        "yieldAll",
        "(Ljava/lang/Iterable;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
        true,
        sequence_scope_yield_all
    ),
    ne!(
        "Lkotlin/sequences/SequenceScope;",
        "yieldAll",
        "(Lkotlin/sequences/Sequence;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
        true,
        sequence_scope_yield_all
    ),
    ne!(
        "Lkotlin/sequences/SequenceScope;",
        "yieldAll",
        "(Ljava/util/Iterator;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
        true,
        sequence_scope_yield_all
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "sequenceOf",
        "([Ljava/lang/Object;)Lkotlin/sequences/Sequence;",
        false,
        sequence_sequence_of
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "emptySequence",
        "()Lkotlin/sequences/Sequence;",
        false,
        sequence_empty
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "asIterable",
        "(Lkotlin/sequences/Sequence;)Ljava/lang/Iterable;",
        false,
        sequence_as_iterable
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "count",
        "(Lkotlin/sequences/Sequence;)I",
        false,
        sequence_count
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "elementAt",
        "(Lkotlin/sequences/Sequence;I)Ljava/lang/Object;",
        false,
        sequence_element_at
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "first",
        "(Lkotlin/sequences/Sequence;)Ljava/lang/Object;",
        false,
        sequence_first
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "firstOrNull",
        "(Lkotlin/sequences/Sequence;)Ljava/lang/Object;",
        false,
        sequence_first_or_null
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "last",
        "(Lkotlin/sequences/Sequence;)Ljava/lang/Object;",
        false,
        sequence_last
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "lastOrNull",
        "(Lkotlin/sequences/Sequence;)Ljava/lang/Object;",
        false,
        sequence_last_or_null
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "maxOrNull",
        "(Lkotlin/sequences/Sequence;)Ljava/lang/Comparable;",
        false,
        sequence_max_or_null
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "toSet",
        "(Lkotlin/sequences/Sequence;)Ljava/util/Set;",
        false,
        sequence_to_set
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "toSortedSet",
        "(Lkotlin/sequences/Sequence;)Ljava/util/SortedSet;",
        false,
        sequence_to_sorted_set
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "toCollection",
        "(Lkotlin/sequences/Sequence;Ljava/util/Collection;)Ljava/util/Collection;",
        false,
        sequence_to_collection
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "joinToString$default",
        "(Lkotlin/sequences/Sequence;Ljava/lang/CharSequence;Ljava/lang/CharSequence;Ljava/lang/CharSequence;ILjava/lang/CharSequence;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Ljava/lang/String;",
        false,
        sequence_join_to_string_default
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "generateSequence",
        "(Ljava/lang/Object;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;",
        false,
        sequence_generate_with_seed
    ),
    ne!(
        "Lkotlin/sequences/SequencesKt;",
        "generateSequence",
        "(Lkotlin/jvm/functions/Function0;)Lkotlin/sequences/Sequence;",
        false,
        sequence_generate
    ),
];
