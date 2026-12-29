//! `equals`, `hashCode` and `toString` of host values that have no entries of
//! their own: collections, tuples, ranges and dates compare by content.

use crate::vm::native::*;

/// What a payload is compared by.
enum Content {
    /// Equal elements in the same order.
    Ordered(Vec<JValue>),
    /// Equal elements in any order.
    Unordered(Vec<JValue>),
    Entries(Vec<(JValue, JValue)>),
    /// Only equal to values of the same class.
    Text(String),
    Number(i64),
}

fn is_a(vm: &mut Vm, value: JValue, desc: &str) -> Result<bool, NatErr> {
    let class = obj_class(vm, value.as_obj());
    let target = vm.ensure_class_by_desc(desc).map_err(nat_fatal)?;
    vm.is_assignable(class, target).map_err(nat_fatal)
}

fn content(vm: &mut Vm, value: JValue) -> Result<Option<Content>, NatErr> {
    let content = match payload(vm, value) {
        Some(Native::Pair(a, b)) => Content::Ordered(vec![*a, *b]),
        Some(Native::Triple(a, b, c)) => Content::Ordered(vec![*a, *b, *c]),
        Some(Native::Map(entries)) => Content::Entries(entries.clone()),
        Some(Native::MapEntry { .. }) => match entry_pair(vm, value) {
            Some(entry) => Content::Entries(vec![entry]),
            None => return Ok(None),
        },
        Some(Native::EpochMillis(n) | Native::LocalDay(n) | Native::Duration(n)) => {
            Content::Number(*n)
        }
        Some(Native::IntRange(a, b)) if a > b => Content::Text(String::new()),
        Some(Native::IntRange(a, b)) => Content::Text(format!("{a}..{b}")),
        Some(Native::LongRange(a, b)) => Content::Text(format!("{a}..{b}")),
        Some(Native::CharRange(a, b)) => Content::Text(format!("{a}..{b}")),
        Some(Native::IntProgression(a, b, step)) => Content::Text(format!("{a}..{b}..{step}")),
        Some(Native::Str(text)) => Content::Text(text.clone()),
        Some(Native::File { path }) => Content::Text(path.clone()),
        Some(Native::List(_) | Native::Set(_) | Native::ArrayDeque(_)) => {
            if is_a(vm, value, "Ljava/util/Set;")? {
                Content::Unordered(coll_elems(vm, value)?)
            } else if is_a(vm, value, "Ljava/util/List;")? {
                Content::Ordered(coll_elems(vm, value)?)
            } else {
                return Ok(None);
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(content))
}

pub(super) fn equals(vm: &mut Vm, a: JValue, b: JValue) -> Result<bool, NatErr> {
    let Some(left) = content(vm, a)? else {
        return Ok(false);
    };
    let (class_a, class_b) = (obj_class(vm, a.as_obj()), obj_class(vm, b.as_obj()));
    let collection = |vm: &mut Vm, value| -> Result<bool, NatErr> {
        Ok(is_a(vm, value, "Ljava/util/Collection;")? || is_a(vm, value, "Ljava/util/Map;")?)
    };
    if class_a != class_b && !(collection(vm, a)? && collection(vm, b)?) {
        return Ok(false);
    }
    let right = match left {
        // Any other implementation of the interface may be on the right.
        Content::Ordered(_) if is_a(vm, b, "Ljava/util/List;")? => {
            Some(Content::Ordered(coll_elems(vm, b)?))
        }
        Content::Unordered(_) if is_a(vm, b, "Ljava/util/Set;")? => {
            Some(Content::Unordered(coll_elems(vm, b)?))
        }
        _ => content(vm, b)?,
    };
    match (left, right) {
        (Content::Text(a), Some(Content::Text(b))) => Ok(a == b),
        (Content::Number(a), Some(Content::Number(b))) => Ok(a == b),
        (Content::Ordered(a), Some(Content::Ordered(b))) => {
            if a.len() != b.len() {
                return Ok(false);
            }
            for (a, b) in a.into_iter().zip(b) {
                if !java_equals(vm, a, b)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        (Content::Unordered(a), Some(Content::Unordered(b))) => {
            if a.len() != b.len() {
                return Ok(false);
            }
            for item in a {
                let mut found = false;
                for other in &b {
                    if java_equals(vm, item, *other)? {
                        found = true;
                        break;
                    }
                }
                if !found {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        (Content::Entries(a), Some(Content::Entries(b))) => {
            if a.len() != b.len() {
                return Ok(false);
            }
            for (key, value) in a {
                let Some(index) = map_find(vm, &b, key)? else {
                    return Ok(false);
                };
                if !java_equals(vm, value, b[index].1)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        _ => Ok(false),
    }
}

pub(super) fn hash(vm: &mut Vm, value: JValue) -> Result<Option<i32>, NatErr> {
    let tuple = matches!(
        payload(vm, value),
        Some(Native::Pair(..) | Native::Triple(..))
    );
    let combine = |hash: i32, item: i32| hash.wrapping_mul(31).wrapping_add(item);
    Ok(content(vm, value)?.map(|content| match content {
        Content::Ordered(items) => items
            .into_iter()
            .fold(i32::from(!tuple), |hash, item| combine(hash, java_hash(vm, item))),
        Content::Unordered(items) => items
            .into_iter()
            .fold(0i32, |hash, item| hash.wrapping_add(java_hash(vm, item))),
        Content::Entries(entries) => entries.into_iter().fold(0i32, |hash, (key, value)| {
            hash.wrapping_add(java_hash(vm, key) ^ java_hash(vm, value))
        }),
        Content::Text(text) => text
            .encode_utf16()
            .fold(0i32, |hash, unit| combine(hash, i32::from(unit))),
        Content::Number(n) => (n ^ (n >> 32)) as i32,
    }))
}

fn iso_date(days: i64) -> String {
    let (year, month, day) = civil::civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// `LocalDateTime.toString()`: seconds and fraction only when they are not zero.
pub(crate) fn iso_date_time(millis: i64) -> String {
    let date = iso_date(millis.div_euclid(civil::DAY_MS));
    format!("{date}T{}", iso_time(millis.rem_euclid(civil::DAY_MS)))
}

fn iso_time(millis: i64) -> String {
    let (_, _, _, hour, minute, second, milli) = civil_components(millis);
    let mut out = format!("{hour:02}:{minute:02}");
    if second != 0 || milli != 0 {
        out.push_str(&format!(":{second:02}"));
    }
    if milli != 0 {
        out.push_str(&format!(".{milli:03}"));
    }
    out
}

pub(super) fn text(vm: &mut Vm, value: JValue) -> Result<Option<String>, NatErr> {
    let class = vm.class_desc_str(obj_class(vm, value.as_obj()));
    let join = |vm: &mut Vm, items: Vec<JValue>| -> Result<String, NatErr> {
        let mut out = String::new();
        for (index, item) in items.into_iter().enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            out.push_str(&to_string_of(vm, item)?);
        }
        Ok(out)
    };
    Ok(Some(match payload(vm, value) {
        _ if class == "kotlin.Unit" => class,
        Some(Native::Pair(index, item)) if class == "kotlin.collections.IndexedValue" => {
            let (index, item) = (*index, *item);
            let (index, item) = (to_string_of(vm, index)?, to_string_of(vm, item)?);
            format!("IndexedValue(index={index}, value={item})")
        }
        Some(Native::Pair(a, b)) => {
            let items = vec![*a, *b];
            format!("({})", join(vm, items)?)
        }
        Some(Native::Triple(a, b, c)) => {
            let items = vec![*a, *b, *c];
            format!("({})", join(vm, items)?)
        }
        Some(Native::MapEntry { .. }) => match content(vm, value)? {
            Some(Content::Entries(entries)) => {
                let (key, value) = entries[0];
                let (key, value) = (to_string_of(vm, key)?, to_string_of(vm, value)?);
                format!("{key}={value}")
            }
            _ => return Ok(None),
        },
        Some(Native::IntRange(a, b)) => format!("{a}..{b}"),
        Some(Native::LongRange(a, b)) => format!("{a}..{b}"),
        Some(Native::CharRange(a, b)) => {
            let (a, b) = (u16str(&[*a as u16]), u16str(&[*b as u16]));
            format!("{a}..{b}")
        }
        Some(Native::IntProgression(a, b, step)) if *step > 0 => format!("{a}..{b} step {step}"),
        Some(Native::IntProgression(a, b, step)) => format!("{a} downTo {b} step {}", -step),
        Some(Native::Enum { name, .. }) => name.clone(),
        Some(Native::LocalDay(days)) => iso_date(*days),
        Some(Native::EpochMillis(millis)) => match class.as_str() {
            "java.time.LocalDateTime" => iso_date_time(*millis),
            "java.time.LocalTime" => iso_time(*millis),
            "java.time.Instant" => instant_iso(*millis),
            _ => return Ok(None),
        },
        Some(Native::List(_) | Native::Set(_) | Native::ArrayDeque(_)) => {
            match content(vm, value)? {
                Some(Content::Ordered(items) | Content::Unordered(items)) => {
                    format!("[{}]", join(vm, items)?)
                }
                _ => return Ok(None),
            }
        }
        _ => return Ok(None),
    }))
}
