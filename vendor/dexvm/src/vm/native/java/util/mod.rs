use crate::vm::native::*;

mod arraydeque;
mod arraylist;
mod arrays;
mod atomic;
mod base64;
mod calendar;
mod collections;
mod condition;
mod count_down_latch;
mod crc32;
mod date;
mod hashmap;
mod hashset;
mod inflater;
mod iterator;
mod linkedhashmap;
mod linkedhashset;
mod list_iterator;
mod locale;
mod map_entry;
mod objects;
mod random;
mod reentrant_lock;
mod regex;
mod resourcebundle;
mod timezone;
mod uuid;
pub(crate) use uuid::random_uuid_string;
mod zip_stream;

pub(crate) use arraylist::*;
pub(crate) use hashmap::*;
pub(crate) use hashset::*;
pub(crate) use iterator::*;
pub(crate) use map_entry::{entry_alloc, entry_pair};
pub(crate) use locale::*;
pub(crate) use reentrant_lock::*;
pub(crate) use regex::pattern::{compile as compile_pattern, quote as quote_pattern};
#[cfg(feature = "jsoup")]
pub(crate) use regex::pattern::compile_plain as compile_java_regex;

// ---------------------------------------------------------------------------
// shared collection helpers
// ---------------------------------------------------------------------------

pub(crate) fn coll_elems(vm: &mut Vm, v: JValue) -> Result<Vec<JValue>, NatErr> {
    match v {
        JValue::Obj(_) => match payload(vm, v) {
            Some(Native::List(items)) => Ok(items.clone()),
            Some(Native::Set(items)) => Ok(items.clone()),
            Some(Native::ArrayDeque(items)) => Ok(items.clone()),
            Some(Native::SFilterList(items)) => Ok(items.clone()),
            Some(Native::IntRange(first, last)) => Ok((*first..=*last).map(JValue::Int).collect()),
            Some(Native::IntProgression(first, last, step)) => {
                let (mut first, last, step) = (*first, *last, *step);
                let mut out = Vec::new();
                if step > 0 {
                    while first <= last {
                        out.push(JValue::Int(first));
                        first += step;
                    }
                } else {
                    while first >= last {
                        out.push(JValue::Int(first));
                        first += step;
                    }
                }
                Ok(out)
            }
            Some(Native::CharRange(first, last)) => {
                // A CharRange used as a Collection<Char> holds boxed
                // Characters (generic erasure), not raw ints.
                let mut out = Vec::new();
                for c in *first..=*last {
                    out.push(alloc(
                        vm,
                        "Ljava/lang/Character;",
                        Native::CharBox(c as u16),
                    )?);
                }
                Ok(out)
            }
            Some(Native::LongRange(first, last)) => {
                Ok((*first..=*last).map(JValue::Long).collect())
            }
            Some(Native::Array(ArrayData::Obj(items))) => Ok(items.clone()),
            // wasm: JsonArray implements List<JsonElement>.
            #[cfg(feature = "tachiyomi")]
            Some(Native::Json(crate::vm::object::JsonVal::Array(items))) => {
                let items = items.clone();
                items
                    .iter()
                    .map(|item| crate::vm::native::serialization::alloc_json_node(vm, item))
                    .collect()
            }
            #[cfg(feature = "jsoup")]
            Some(Native::JsoupElements { doc, ids }) => {
                let doc = doc.clone();
                let ids = ids.clone();
                ids.into_iter()
                    .map(|id| crate::vm::native::jsoup::node_value(vm, &doc, id))
                    .collect()
            }
            _ => {
                if crate::vm::trace_enabled() {
                    let payload_desc = payload(vm, v)
                        .map(|p| {
                            let name = match p {
                                Native::List(_) => "List",
                                Native::Set(_) => "Set",
                                Native::ArrayDeque(_) => "ArrayDeque",
                                Native::Json(_) => "Json",
                                Native::Str(_) => "Str",
                                Native::Opaque => "Opaque",
                                Native::SPPage { .. } => "SPPage",
                                Native::SChapter { .. } => "SChapter",
                                Native::SManga { .. } => "SManga",
                                _ => "other",
                            };
                            name.to_string()
                        })
                        .unwrap_or_else(|| "none".to_string());
                    eprintln!(
                        "DEXTRACE coll_elems fail: value={v:?} class={} payload={payload_desc}",
                        if let JValue::Obj(o) = v {
                            let cls = vm.arena.objects[o as usize].class;
                            vm.class_desc_str(cls)
                        } else {
                            "-".into()
                        }
                    );
                }
                iterate_guest(vm, v)
            }
        },
        JValue::Null => Err(npe(vm)),
        _ => Err(iae(vm, "not a collection")),
    }
}

/// Drains the iterator of an `Iterable` the extension implements itself.
fn iterate_guest(vm: &mut Vm, iterable: JValue) -> Result<Vec<JValue>, NatErr> {
    let iface = vm
        .ensure_class_by_desc("Ljava/lang/Iterable;")
        .map_err(nat_fatal)?;
    let class = obj_class(vm, iterable.as_obj());
    if !vm.is_assignable(class, iface).map_err(nat_fatal)? {
        return Err(iae(vm, "not a collection"));
    }
    let iterator = inv_virt(vm, iterable, "iterator", "()Ljava/util/Iterator;", &[])?;
    let mut items = Vec::new();
    loop {
        let more = inv_virt(vm, iterator, "hasNext", "()Z", &[])?;
        if int_of(vm, more) == 0 {
            return Ok(items);
        }
        items.push(inv_virt(vm, iterator, "next", "()Ljava/lang/Object;", &[])?);
    }
}

/// The entries of a map, including one the extension implements itself.
pub(crate) fn map_pairs(vm: &mut Vm, map: JValue) -> Result<Vec<(JValue, JValue)>, NatErr> {
    if let Some(Native::Map(entries)) = payload(vm, map) {
        return Ok(entries.clone());
    }
    if map.is_null_ref() {
        return Err(npe(vm));
    }
    let entries = inv_virt(vm, map, "entrySet", "()Ljava/util/Set;", &[])?;
    let mut pairs = Vec::new();
    for entry in coll_elems(vm, entries)? {
        let key = inv_virt(vm, entry, "getKey", "()Ljava/lang/Object;", &[])?;
        let value = inv_virt(vm, entry, "getValue", "()Ljava/lang/Object;", &[])?;
        pairs.push((key, value));
    }
    Ok(pairs)
}

pub(crate) fn list_alloc(vm: &mut Vm, items: Vec<JValue>) -> Result<JValue, NatErr> {
    if crate::vm::trace_enabled()
        && items.iter().any(|v| matches!(v, JValue::Int(i) if *i == 0))
    {
        eprintln!("DEXTRACE list_alloc WITH INT(0): {items:?}");
        if let Some(f) = vm.frames.last() {
            let cls = &vm.classes[f.class as usize];
            let name = cls
                .methods
                .get(f.slot as usize)
                .map(|m| vm.str_of(m.name))
                .unwrap_or("?");
            eprintln!("DEXTRACE   caller: {}.{}", vm.class_desc_str(f.class), name);
        }
        eprintln!("{}", std::backtrace::Backtrace::force_capture());
    }
    alloc(vm, "Ljava/util/ArrayList;", Native::List(items))
}

pub(crate) fn set_alloc(vm: &mut Vm, items: Vec<JValue>) -> Result<JValue, NatErr> {
    alloc(vm, "Ljava/util/HashSet;", Native::Set(items))
}

// ---------------------------------------------------------------------------
// AbstractCollection / AbstractMap: dispatch by backing payload so a List-
// or Set-shaped shim class that falls through to the shared Abstract*
// superclass still resolves to the right concrete implementation.
// ---------------------------------------------------------------------------

pub(crate) fn coll_generic_add(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Set(_)) => set_add(vm, args),
        _ => list_add(vm, args),
    }
}

pub(crate) fn coll_generic_remove(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Set(_)) => set_remove(vm, args),
        _ => list_remove_obj(vm, args),
    }
}

pub(crate) fn coll_generic_clear(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Set(_)) => set_clear(vm, args),
        _ => list_clear(vm, args),
    }
}

pub(crate) fn coll_generic_contains(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Set(_)) => set_contains(vm, args),
        _ => list_contains(vm, args),
    }
}

pub(crate) fn coll_generic_add_all(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Set(_)) => set_add_all(vm, args),
        _ => list_add_all(vm, args),
    }
}

pub(crate) fn coll_generic_contains_all(vm: &mut Vm, args: &[JValue]) -> R {
    let needle = coll_elems(vm, args[1])?;
    let haystack = coll_elems(vm, args[0])?;
    for n in needle {
        let mut found = false;
        for h in &haystack {
            if java_equals(vm, *h, n)? {
                found = true;
                break;
            }
        }
        if !found {
            return Ok(JValue::Int(0));
        }
    }
    Ok(JValue::Int(1))
}

/// All java.util native tables, grouped for `register`.
pub(crate) const UTIL_TABLE: &[&[NativeEntry]] = &[
    crc32::TABLE,
    arraydeque::TABLE,
    arraylist::TABLE,
    arraylist::COW_TABLE,
    arrays::TABLE,
    atomic::TABLE,
    base64::TABLE,
    calendar::TABLE,
    count_down_latch::TABLE,
    collections::TABLE,
    hashmap::CHM_TABLE,
    hashmap::ABSTRACT_MAP_TABLE,
    condition::TABLE,
    date::TABLE,
    hashmap::TABLE,
    hashset::TABLE,
    inflater::TABLE,
    iterator::TABLE,
    list_iterator::TABLE,
    linkedhashmap::TABLE,
    linkedhashset::TABLE,
    locale::TABLE,
    map_entry::TABLE,
    objects::TABLE,
    random::TABLE,
    resourcebundle::TABLE,
    reentrant_lock::TABLE,
    regex::matcher::TABLE,
    regex::pattern::TABLE,
    timezone::TABLE,
    uuid::TABLE,
    zip_stream::TABLE,
];
