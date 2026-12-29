use log::debug;

use crate::vm::native::*;

// ---- java.util.HashMap ----

fn tree_map_init_cmp(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::Map(entries)) = payload_mut(vm, args[0]) {
        entries.clear();
    } else if let Some(object) = vm.arena.get_mut(args[0].as_obj()) {
        object.native = Some(Native::Map(Vec::new()));
    }
    vm.instance_field_set(args[0].as_obj(), "cmp", args[1]);
    Ok(JValue::Null)
}

fn tree_map_put(vm: &mut Vm, args: &[JValue]) -> R {
    let old = map_put(vm, args)?;
    let cmp = vm.instance_field(args[0].as_obj(), "cmp").unwrap_or(JValue::Null);
    if !cmp.is_null_ref() {
        if let Some(Native::Map(entries)) = payload_mut(vm, args[0]) {
            let mut items = std::mem::take(entries);
            crate::vm::native::sort_entries_with(vm, &mut items, cmp)?;
            if let Some(Native::Map(entries)) = payload_mut(vm, args[0]) {
                *entries = items;
            }
        }
    }
    Ok(old)
}

fn tree_map_first_key(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Map(entries)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    match entries.first() {
        Some((key, _)) => Ok(*key),
        None => Err(NatErr::Throw(vm.throwable_of("Ljava/util/NoSuchElementException;", ""))),
    }
}

fn tree_map_last_key(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Map(entries)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    match entries.last() {
        Some((key, _)) => Ok(*key),
        None => Err(NatErr::Throw(vm.throwable_of("Ljava/util/NoSuchElementException;", ""))),
    }
}

pub(crate) fn map_init(vm: &mut Vm, args: &[JValue]) -> R {
    let entries = if args.len() > 1 && !args[1].is_null() {
        match args[1] {
            JValue::Obj(_) => map_entries_of(vm, args[1])?,
            _ => Vec::new(),
        }
    } else {
        Vec::new()
    };
    let Some(n) = payload_mut(vm, args[0]) else {
        debug!("MAP_INIT: no payload for {:?} args={}", args[0], args.len());
        return Err(npe(vm));
    };
    match n {
        Native::Map(dst) => *dst = entries,
        other => {
            debug!(
                "MAP_INIT: wrong payload variant {:?}",
                std::mem::discriminant(other)
            );
            return Err(npe(vm));
        }
    }
    Ok(JValue::Null)
}

/// The entries of a `Map` argument, a `JsonObject` included.
pub(crate) fn map_entries_of(vm: &mut Vm, map: JValue) -> Result<Vec<(JValue, JValue)>, NatErr> {
    match payload(vm, map) {
        Some(Native::Map(entries)) => return Ok(entries.clone()),
        #[cfg(feature = "tachiyomi")]
        Some(Native::Json(crate::vm::object::JsonVal::Object(entries))) => {
            let entries = entries.clone();
            let mut out = Vec::with_capacity(entries.len());
            for (key, value) in &entries {
                let key = new_str(vm, key);
                out.push((key, crate::vm::native::serialization::alloc_json_node(vm, value)?));
            }
            return Ok(out);
        }
        _ => {}
    }
    if map.is_null_ref() {
        return Err(npe(vm));
    }
    // A map class of the extension.
    let entries = inv_virt(vm, map, "entrySet", "()Ljava/util/Set;", &[])?;
    let mut out = Vec::new();
    for entry in coll_elems(vm, entries)? {
        let key = inv_virt(vm, entry, "getKey", "()Ljava/lang/Object;", &[])?;
        let value = inv_virt(vm, entry, "getValue", "()Ljava/lang/Object;", &[])?;
        out.push((key, value));
    }
    Ok(out)
}

pub(crate) fn map_size(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Map(entries)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Int(entries.len() as i32))
}

pub(crate) fn map_is_empty(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Map(entries)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Int(i32::from(entries.is_empty())))
}

pub(crate) fn map_find(
    vm: &mut Vm,
    entries: &[(JValue, JValue)],
    key: JValue,
) -> Result<Option<usize>, NatErr> {
    if let Some(position) = plain_position(vm, entries.iter().map(|(k, _)| *k), key) {
        return Ok(position);
    }
    let kh = java_hash(vm, key);
    for (i, (ek, _)) in entries.iter().enumerate() {
        if java_hash(vm, *ek) == kh && java_equals(vm, *ek, key)? {
            return Ok(Some(i));
        }
    }
    Ok(None)
}

/// The position of `key` in the map object `map`.
pub(crate) fn map_position(vm: &mut Vm, map: JValue, key: JValue) -> Result<Option<usize>, NatErr> {
    let Some(Native::Map(entries)) = payload(vm, map) else {
        return Err(npe(vm));
    };
    if let Some(position) = plain_position(vm, entries.iter().map(|(k, _)| *k), key) {
        return Ok(position);
    }
    let entries = entries.clone();
    map_find(vm, &entries, key)
}

pub(crate) fn map_entries_mut(vm: &mut Vm, map: JValue) -> Result<&mut Vec<(JValue, JValue)>, NatErr> {
    if !matches!(payload(vm, map), Some(Native::Map(_))) {
        return Err(npe(vm));
    }
    match payload_mut(vm, map) {
        Some(Native::Map(entries)) => Ok(entries),
        _ => unreachable!("payload checked"),
    }
}

pub(crate) fn map_get(vm: &mut Vm, args: &[JValue]) -> R {
    map_get_default(vm, &[args[0], args[1], JValue::Null])
}

pub(crate) fn map_get_default(vm: &mut Vm, args: &[JValue]) -> R {
    let position = map_position(vm, args[0], args[1])?;
    let entries = map_entries_mut(vm, args[0])?;
    Ok(position.map_or(args[2], |i| entries[i].1))
}

pub(crate) fn map_put(vm: &mut Vm, args: &[JValue]) -> R {
    let position = map_position(vm, args[0], args[1])?;
    let entries = map_entries_mut(vm, args[0])?;
    Ok(match position {
        Some(i) => std::mem::replace(&mut entries[i].1, args[2]),
        None => {
            entries.push((args[1], args[2]));
            JValue::Null
        }
    })
}

pub(crate) fn map_put_all(vm: &mut Vm, args: &[JValue]) -> R {
    for (key, value) in map_entries_of(vm, args[1])? {
        map_put(vm, &[args[0], key, value])?;
    }
    Ok(JValue::Null)
}

pub(crate) fn map_put_if_absent(vm: &mut Vm, args: &[JValue]) -> R {
    let position = map_position(vm, args[0], args[1])?;
    let entries = map_entries_mut(vm, args[0])?;
    match position {
        Some(i) if !entries[i].1.is_null_ref() => return Ok(entries[i].1),
        Some(i) => entries[i].1 = args[2],
        None => entries.push((args[1], args[2])),
    }
    Ok(JValue::Null)
}

pub(crate) fn map_compute_if_absent(vm: &mut Vm, args: &[JValue]) -> R {
    let known = map_get(vm, args)?;
    if !known.is_null_ref() {
        return Ok(known);
    }
    let value = inv_virt(
        vm,
        args[2],
        "apply",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        &[args[1]],
    )?;
    if !value.is_null_ref() {
        map_put(vm, &[args[0], args[1], value])?;
    }
    Ok(value)
}

pub(crate) fn map_contains_key(vm: &mut Vm, args: &[JValue]) -> R {
    let position = map_position(vm, args[0], args[1])?;
    Ok(JValue::Int(i32::from(position.is_some())))
}

pub(crate) fn map_contains_value(vm: &mut Vm, args: &[JValue]) -> R {
    let entries = match payload(vm, args[0]) {
        Some(Native::Map(entries)) => entries.clone(),
        _ => return Err(npe(vm)),
    };
    let target = args[1];
    for (_, v) in &entries {
        if java_equals(vm, *v, target)? {
            return Ok(JValue::Int(1));
        }
    }
    Ok(JValue::Int(0))
}

pub(crate) fn map_remove(vm: &mut Vm, args: &[JValue]) -> R {
    let position = map_position(vm, args[0], args[1])?;
    let Some(wanted) = args.get(2) else {
        let entries = map_entries_mut(vm, args[0])?;
        return Ok(position.map_or(JValue::Null, |i| entries.remove(i).1));
    };
    // `remove(key, value)`
    let Some(i) = position else {
        return Ok(JValue::Int(0));
    };
    let value = map_entries_mut(vm, args[0])?[i].1;
    if !java_equals(vm, value, *wanted)? {
        return Ok(JValue::Int(0));
    }
    map_entries_mut(vm, args[0])?.remove(i);
    Ok(JValue::Int(1))
}

pub(crate) fn map_clear(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::Map(dst) => dst.clear(),
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) fn map_keys(vm: &mut Vm, args: &[JValue]) -> R {
    let entries = match payload(vm, args[0]) {
        Some(Native::Map(entries)) => entries.clone(),
        _ => return Err(npe(vm)),
    };
    let keys: Vec<JValue> = entries.iter().map(|(k, _)| *k).collect();
    set_alloc(vm, keys)
}

pub(crate) fn map_values(vm: &mut Vm, args: &[JValue]) -> R {
    let entries = match payload(vm, args[0]) {
        Some(Native::Map(entries)) => entries.clone(),
        _ => return Err(npe(vm)),
    };
    let vals: Vec<JValue> = entries.iter().map(|(_, v)| *v).collect();
    set_alloc(vm, vals)
}

pub(crate) fn map_entries(vm: &mut Vm, args: &[JValue]) -> R {
    let map_id = args[0].as_obj();
    let entries = match payload(vm, JValue::Obj(map_id)) {
        Some(Native::Map(entries)) => entries.len(),
        _ => return Err(npe(vm)),
    };
    let mut out = Vec::with_capacity(entries);
    for i in 0..entries {
        out.push(entry_alloc(vm, map_id, i)?);
    }
    set_alloc(vm, out)
}

pub(crate) fn map_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let entries = match payload(vm, args[0]) {
        Some(Native::Map(entries)) => entries.clone(),
        _ => return Err(npe(vm)),
    };
    let mut s = String::from("{");
    for (i, (k, v)) in entries.iter().enumerate() {
        if i > 0 {
            s.push_str(", ");
        }
        s.push_str(&to_string_of(vm, *k)?);
        s.push('=');
        s.push_str(&to_string_of(vm, *v)?);
    }
    s.push('}');
    Ok(new_str(vm, &s))
}

/// Native methods for Ljava/util/HashMap;
/// `ConcurrentHashMap.newKeySet()`.
fn concurrent_new_key_set(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Ljava/util/concurrent/ConcurrentHashMap$KeySetView;",
        Native::Set(Vec::new()),
    )
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Ljava/util/TreeMap;", "<init>", "(Ljava/util/Comparator;)V", true, tree_map_init_cmp),
    ne!("Ljava/util/TreeMap;", "<init>", "()V", true, map_init),
    ne!("Ljava/util/TreeMap;", "put", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;", true, tree_map_put),
    ne!("Ljava/util/TreeMap;", "firstKey", "()Ljava/lang/Object;", true, tree_map_first_key),
    ne!("Ljava/util/TreeMap;", "lastKey", "()Ljava/lang/Object;", true, tree_map_last_key),
    ne!("Ljava/util/HashMap;", "<init>", "()V", true, map_init),
    ne!("Ljava/util/HashMap;", "<init>", "(I)V", true, map_init),
    ne!("Ljava/util/HashMap;", "<init>", "(IF)V", true, map_init),
    ne!(
        "Ljava/util/HashMap;",
        "<init>",
        "(Ljava/util/Map;)V",
        true,
        map_init
    ),
    ne!("Ljava/util/HashMap;", "size", "()I", true, map_size),
    ne!("Ljava/util/HashMap;", "isEmpty", "()Z", true, map_is_empty),
    ne!(
        "Ljava/util/HashMap;",
        "get",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        map_get
    ),
    ne!(
        "Ljava/util/HashMap;",
        "getOrDefault",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        map_get_default
    ),
    ne!(
        "Ljava/util/HashMap;",
        "put",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        map_put
    ),
    ne!(
        "Ljava/util/HashMap;",
        "putAll",
        "(Ljava/util/Map;)V",
        true,
        map_put_all
    ),
    ne!(
        "Ljava/util/HashMap;",
        "putIfAbsent",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        map_put_if_absent
    ),
    ne!(
        "Ljava/util/HashMap;",
        "computeIfAbsent",
        "(Ljava/lang/Object;Ljava/util/function/Function;)Ljava/lang/Object;",
        true,
        map_compute_if_absent
    ),
    ne!(
        "Ljava/util/HashMap;",
        "containsKey",
        "(Ljava/lang/Object;)Z",
        true,
        map_contains_key
    ),
    ne!(
        "Ljava/util/HashMap;",
        "containsValue",
        "(Ljava/lang/Object;)Z",
        true,
        map_contains_value
    ),
    ne!(
        "Ljava/util/HashMap;",
        "remove",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        map_remove
    ),
    ne!(
        "Ljava/util/HashMap;",
        "remove",
        "(Ljava/lang/Object;Ljava/lang/Object;)Z",
        true,
        map_remove
    ),
    ne!("Ljava/util/HashMap;", "clear", "()V", true, map_clear),
    ne!(
        "Ljava/util/HashMap;",
        "keySet",
        "()Ljava/util/Set;",
        true,
        map_keys
    ),
    ne!(
        "Ljava/util/HashMap;",
        "values",
        "()Ljava/util/Collection;",
        true,
        map_values
    ),
    ne!(
        "Ljava/util/HashMap;",
        "entrySet",
        "()Ljava/util/Set;",
        true,
        map_entries
    ),
    ne!(
        "Ljava/util/HashMap;",
        "toString",
        "()Ljava/lang/String;",
        true,
        map_to_string
    ),
];

/// Fallback for classes that extend `AbstractMap` directly (or via a
/// concrete Map that doesn't override these) and still carry a `Native::Map`
/// payload from their own `<init>`.
pub(crate) const ABSTRACT_MAP_TABLE: &[NativeEntry] = &[
    ne!("Ljava/util/AbstractMap;", "size", "()I", true, map_size),
    ne!(
        "Ljava/util/AbstractMap;",
        "isEmpty",
        "()Z",
        true,
        map_is_empty
    ),
    ne!(
        "Ljava/util/AbstractMap;",
        "get",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        map_get
    ),
    ne!(
        "Ljava/util/AbstractMap;",
        "put",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        map_put
    ),
    ne!(
        "Ljava/util/AbstractMap;",
        "containsKey",
        "(Ljava/lang/Object;)Z",
        true,
        map_contains_key
    ),
    ne!(
        "Ljava/util/AbstractMap;",
        "remove",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        map_remove
    ),
];

/// Same API surface for java.util.concurrent.ConcurrentHashMap.
pub(crate) const CHM_TABLE: &[NativeEntry] = &[
    ne!(
        "Ljava/util/concurrent/ConcurrentMap;",
        "putIfAbsent",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        map_put_if_absent
    ),
    ne!("Ljava/util/concurrent/ConcurrentHashMap;", "newKeySet", "()Ljava/util/concurrent/ConcurrentHashMap$KeySetView;", false, concurrent_new_key_set),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "<init>",
        "()V",
        true,
        map_init
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "<init>",
        "(I)V",
        true,
        map_init
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "<init>",
        "(IF)V",
        true,
        map_init
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "<init>",
        "(Ljava/util/Map;)V",
        true,
        map_init
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "size",
        "()I",
        true,
        map_size
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "isEmpty",
        "()Z",
        true,
        map_is_empty
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "get",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        map_get
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "getOrDefault",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        map_get_default
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "put",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        map_put
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "putAll",
        "(Ljava/util/Map;)V",
        true,
        map_put_all
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "putIfAbsent",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        map_put_if_absent
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "containsKey",
        "(Ljava/lang/Object;)Z",
        true,
        map_contains_key
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "containsValue",
        "(Ljava/lang/Object;)Z",
        true,
        map_contains_value
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "remove",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        map_remove
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "remove",
        "(Ljava/lang/Object;Ljava/lang/Object;)Z",
        true,
        map_remove
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "clear",
        "()V",
        true,
        map_clear
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "keySet",
        "()Ljava/util/Set;",
        true,
        map_keys
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "values",
        "()Ljava/util/Collection;",
        true,
        map_values
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "entrySet",
        "()Ljava/util/Set;",
        true,
        map_entries
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "toString",
        "()Ljava/lang/String;",
        true,
        map_to_string
    ),
    ne!(
        "Ljava/util/concurrent/ConcurrentHashMap;",
        "computeIfAbsent",
        "(Ljava/lang/Object;Ljava/util/function/Function;)Ljava/lang/Object;",
        true,
        map_compute_if_absent
    ),
];
