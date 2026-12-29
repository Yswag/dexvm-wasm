//! java.util.Iterator host shims.

use crate::vm::native::*;

pub(crate) fn iter_has_next(vm: &mut Vm, args: &[JValue]) -> R {
    if matches!(payload(vm, args[0]), Some(Native::SeqIter { .. })) {
        return Ok(JValue::Int(i32::from(seq_guest_has_next(vm, args[0])?)));
    }
    let Some(Native::Iter(k)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    let idx = match &k {
        IterKind::List { idx, .. }
        | IterKind::Set { idx, .. }
        | IterKind::MapEntries { idx, .. }
        | IterKind::MapKeys { idx, .. }
        | IterKind::MapValues { idx, .. } => *idx,
        #[cfg(feature = "jsoup")]
        IterKind::Jsoup { idx, .. } => *idx,
    };
    let len = match &k {
        IterKind::List { list, .. } => match payload(vm, JValue::Obj(*list)) {
            Some(Native::List(items)) => items.len(),
            #[cfg(feature = "jsoup")]
            Some(Native::SFilterList(items)) => items.len(),
            _ => return Err(npe(vm)),
        },
        IterKind::Set { set, .. } => match payload(vm, JValue::Obj(*set)) {
            Some(Native::Set(items)) => items.len(),
            _ => return Err(npe(vm)),
        },
        IterKind::MapEntries { map, .. }
        | IterKind::MapKeys { map, .. }
        | IterKind::MapValues { map, .. } => match payload(vm, JValue::Obj(*map)) {
            Some(Native::Map(entries)) => entries.len(),
            _ => return Err(npe(vm)),
        },
        #[cfg(feature = "jsoup")]
        IterKind::Jsoup { ids, .. } => ids.len(),
    };
    // `cursor != size`, so a list that shrank is noticed by `next()`.
    let more = match &k {
        IterKind::List { .. } => idx != len,
        _ => idx < len,
    };
    Ok(JValue::Int(i32::from(more)))
}

pub(crate) fn iter_next(vm: &mut Vm, args: &[JValue]) -> R {
    if matches!(payload(vm, args[0]), Some(Native::SeqIter { .. })) {
        return seq_guest_next(vm, args[0]);
    }
    let k = match payload(vm, args[0]) {
        Some(Native::Iter(k)) => k.clone(),
        _ => return Err(npe(vm)),
    };
    let item = match &k {
        IterKind::List { list, idx, len } => match payload(vm, JValue::Obj(*list)) {
            Some(Native::List(items)) if items.len() != *len => {
                let error = "Ljava/util/ConcurrentModificationException;";
                Err(NatErr::Throw(vm.throwable_of(error, "")))
            }
            Some(Native::List(items)) => items.get(*idx).copied().ok_or_else(|| no_such_elem(vm)),
            #[cfg(feature = "jsoup")]
            Some(Native::SFilterList(items)) => {
                items.get(*idx).copied().ok_or_else(|| no_such_elem(vm))
            }
            _ => Err(npe(vm)),
        },
        IterKind::Set { set, idx } => match payload(vm, JValue::Obj(*set)) {
            Some(Native::Set(items)) => items.get(*idx).copied().ok_or_else(|| no_such_elem(vm)),
            _ => Err(npe(vm)),
        },
        IterKind::MapEntries { map, idx } => entry_alloc(vm, *map, *idx),
        IterKind::MapKeys { map, idx } => match payload(vm, JValue::Obj(*map)) {
            Some(Native::Map(entries)) => entries
                .get(*idx)
                .map(|(k, _)| *k)
                .ok_or_else(|| no_such_elem(vm)),
            _ => Err(npe(vm)),
        },
        IterKind::MapValues { map, idx } => match payload(vm, JValue::Obj(*map)) {
            Some(Native::Map(entries)) => entries
                .get(*idx)
                .map(|(_, v)| *v)
                .ok_or_else(|| no_such_elem(vm)),
            _ => Err(npe(vm)),
        },
        #[cfg(feature = "jsoup")]
        IterKind::Jsoup { doc, ids, idx } => match ids.get(*idx) {
            Some(id) => crate::vm::native::jsoup::node_value(vm, doc, *id),
            None => Err(no_such_elem(vm)),
        },
    }?;
    let next_idx = match &k {
        IterKind::List { idx, .. }
        | IterKind::Set { idx, .. }
        | IterKind::MapEntries { idx, .. }
        | IterKind::MapKeys { idx, .. }
        | IterKind::MapValues { idx, .. } => *idx,
        #[cfg(feature = "jsoup")]
        IterKind::Jsoup { idx, .. } => *idx,
    } + 1;
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::Iter(k2) => match k2 {
            IterKind::List { idx: i, .. }
            | IterKind::Set { idx: i, .. }
            | IterKind::MapEntries { idx: i, .. }
            | IterKind::MapKeys { idx: i, .. }
            | IterKind::MapValues { idx: i, .. } => *i = next_idx,
            #[cfg(feature = "jsoup")]
            IterKind::Jsoup { idx: i, .. } => *i = next_idx,
        },
        _ => return Err(npe(vm)),
    }
    Ok(item)
}

/// Removes the element `next()` returned last.
pub(crate) fn iter_remove(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Iter(kind)) = payload(vm, args[0]) else {
        return Err(uoe(vm, "remove"));
    };
    let (owner, idx) = match kind {
        IterKind::List { list, idx, .. } => (*list, *idx),
        IterKind::Set { set, idx } => (*set, *idx),
        IterKind::MapEntries { map, idx }
        | IterKind::MapKeys { map, idx }
        | IterKind::MapValues { map, idx } => (*map, *idx),
        #[cfg(feature = "jsoup")]
        IterKind::Jsoup { .. } => return Err(uoe(vm, "remove")),
    };
    let last = idx
        .checked_sub(1)
        .ok_or_else(|| NatErr::Throw(vm.err_ise("")))?;
    match payload_mut(vm, JValue::Obj(owner)) {
        Some(Native::List(items) | Native::Set(items)) if last < items.len() => {
            items.remove(last);
        }
        Some(Native::Map(entries)) if last < entries.len() => {
            entries.remove(last);
        }
        _ => return Err(uoe(vm, "remove")),
    }
    if let Some(Native::Iter(kind)) = payload_mut(vm, args[0]) {
        match kind {
            IterKind::List { idx, len, .. } => {
                *idx = last;
                *len -= 1;
            }
            IterKind::Set { idx, .. }
            | IterKind::MapEntries { idx, .. }
            | IterKind::MapKeys { idx, .. }
            | IterKind::MapValues { idx, .. } => *idx = last,
            #[cfg(feature = "jsoup")]
            IterKind::Jsoup { .. } => {}
        }
    }
    Ok(JValue::Null)
}

#[cfg(feature = "jsoup")]
pub(crate) fn abstract_collection_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::JsoupElements { doc, ids }) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    alloc(
        vm,
        "Ljava/util/Iterator;",
        Native::Iter(IterKind::Jsoup {
            doc: doc.clone(),
            ids: ids.clone(),
            idx: 0,
        }),
    )
}

/// Native methods for Ljava/util/Iterator;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Ljava/util/Iterator;",
        "hasNext",
        "()Z",
        true,
        iter_has_next
    ),
    ne!(
        "Ljava/util/Iterator;",
        "next",
        "()Ljava/lang/Object;",
        true,
        iter_next
    ),
    ne!("Ljava/util/Iterator;", "remove", "()V", true, iter_remove),
    #[cfg(feature = "jsoup")]
    ne!(
        "Ljava/util/AbstractCollection;",
        "iterator",
        "()Ljava/util/Iterator;",
        true,
        abstract_collection_iterator
    ),
];
