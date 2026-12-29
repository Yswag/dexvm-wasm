//! java.util.Map$Entry host shims.

use crate::vm::native::*;

// ---- java.util.Map$Entry / java.util.Iterator ----

pub(crate) fn entry_alloc(vm: &mut Vm, map: u32, idx: usize) -> R {
    let entry = match payload(vm, JValue::Obj(map)) {
        Some(Native::Map(entries)) => entries.get(idx).copied(),
        _ => None,
    };
    let Some((key, value)) = entry else {
        return Err(no_such_elem(vm));
    };
    let entry = Native::MapEntry {
        map,
        idx,
        key,
        value,
    };
    alloc(vm, "Ljava/util/Map$Entry;", entry)
}

/// Where the entry is in its map now, if it is still there.
fn entry_position(vm: &Vm, entry: JValue) -> Option<(u32, usize)> {
    let Some(Native::MapEntry { map, idx, key, .. }) = payload(vm, entry) else {
        return None;
    };
    let Some(Native::Map(entries)) = payload(vm, JValue::Obj(*map)) else {
        return None;
    };
    if entries.get(*idx).is_some_and(|(k, _)| k == key) {
        return Some((*map, *idx));
    }
    let idx = entries.iter().position(|(k, _)| k == key)?;
    Some((*map, idx))
}

/// `(key, value)`, following changes made through the map.
pub(crate) fn entry_pair(vm: &Vm, entry: JValue) -> Option<(JValue, JValue)> {
    let Some(Native::MapEntry { key, value, .. }) = payload(vm, entry) else {
        return None;
    };
    let live = entry_position(vm, entry).and_then(|(map, idx)| match payload(vm, JValue::Obj(map)) {
        Some(Native::Map(entries)) => entries.get(idx).copied(),
        _ => None,
    });
    Some(live.unwrap_or((*key, *value)))
}

pub(crate) fn entry_get_key(vm: &mut Vm, args: &[JValue]) -> R {
    entry_pair(vm, args[0]).map(|(key, _)| key).ok_or_else(|| npe(vm))
}

pub(crate) fn entry_get_value(vm: &mut Vm, args: &[JValue]) -> R {
    entry_pair(vm, args[0]).map(|(_, value)| value).ok_or_else(|| npe(vm))
}

pub(crate) fn entry_set_value(vm: &mut Vm, args: &[JValue]) -> R {
    let (_, old) = entry_pair(vm, args[0]).ok_or_else(|| npe(vm))?;
    if let Some((map, idx)) = entry_position(vm, args[0]) {
        if let Some(Native::Map(entries)) = payload_mut(vm, JValue::Obj(map)) {
            entries[idx].1 = args[1];
        }
    }
    if let Some(Native::MapEntry { value, .. }) = payload_mut(vm, args[0]) {
        *value = args[1];
    }
    Ok(old)
}

/// Native methods for Ljava/util/Map$Entry;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Ljava/util/Map$Entry;",
        "getKey",
        "()Ljava/lang/Object;",
        true,
        entry_get_key
    ),
    ne!(
        "Ljava/util/Map$Entry;",
        "getValue",
        "()Ljava/lang/Object;",
        true,
        entry_get_value
    ),
    ne!(
        "Ljava/util/Map$Entry;",
        "setValue",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        entry_set_value
    ),
];
