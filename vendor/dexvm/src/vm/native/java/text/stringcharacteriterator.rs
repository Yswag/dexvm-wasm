//! `java.text.StringCharacterIterator`: a string with a cursor, used by ICU's
//! StringSearch and BreakIterator.

use crate::vm::native::*;

fn init(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[1])?;
    let value = new_str(vm, &text);
    if let Some(object) = vm.arena.get_mut(args[0].as_obj()) {
        object.native = Some(Native::Opaque);
    }
    vm.instance_field_set(args[0].as_obj(), "text", value);
    vm.instance_field_set(args[0].as_obj(), "pos", JValue::Int(0));
    Ok(JValue::Null)
}

pub(crate) fn get_text(vm: &Vm, v: JValue) -> Option<String> {
    if let Some(Native::Str(text)) = payload(vm, v) {
        return Some(text.clone());
    }
    let JValue::Obj(id) = v else {
        return None;
    };
    match vm.instance_field(id, "text") {
        Some(JValue::Obj(text)) => match payload(vm, JValue::Obj(text)) {
            Some(Native::Str(s)) => Some(s.clone()),
            _ => None,
        },
        _ => None,
    }
}

fn first(vm: &mut Vm, args: &[JValue]) -> R {
    vm.instance_field_set(args[0].as_obj(), "pos", JValue::Int(0));
    let ch = get_text(vm, args[0])
        .and_then(|t| t.chars().next())
        .map_or(0xffff, |c| c as i32);
    Ok(JValue::Int(ch))
}

fn next(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(text) = get_text(vm, args[0]) else {
        return Ok(JValue::Int(-1));
    };
    let pos = match vm.instance_field(args[0].as_obj(), "pos") {
        Some(JValue::Int(pos)) => pos,
        _ => 0,
    };
    let Some(start) = text.get(pos as usize..) else {
        return Ok(JValue::Int(-1));
    };
    let step = start.chars().next().map_or(1, |c| c.len_utf8()) as i32;
    let at = pos + step;
    vm.instance_field_set(args[0].as_obj(), "pos", JValue::Int(at));
    let ch = start.chars().next().unwrap_or('\u{ffff}') as i32;
    Ok(JValue::Int(ch))
}

fn current(vm: &mut Vm, args: &[JValue]) -> R {
    let pos = match vm.instance_field(args[0].as_obj(), "pos") {
        Some(JValue::Int(pos)) => pos.max(0) as usize,
        _ => 0,
    };
    Ok(JValue::Int(get_text(vm, args[0]).and_then(|t| t.chars().nth(pos)).map_or(0xffff, |c| c as i32)))
}

fn get_index(vm: &mut Vm, args: &[JValue]) -> R {
    match vm.instance_field(args[0].as_obj(), "pos") {
        Some(JValue::Int(pos)) => Ok(JValue::Int(pos)),
        _ => Ok(JValue::Int(0)),
    }
}

fn get_end_index(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(get_text(vm, args[0]).map_or(0, |t| t.len() as i32)))
}

fn get_begin_index(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(0))
}

fn character_at(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(text) = get_text(vm, args[0]) else {
        return Ok(JValue::Int(0xFFFF));
    };
    let pos = int_of(vm, args[1]) as usize;
    vm.instance_field_set(args[0].as_obj(), "pos", JValue::Int(pos as i32));
    Ok(JValue::Int(text.chars().nth(pos).map_or(0xffff, |c| c as i32)))
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Ljava/text/StringCharacterIterator;", "<init>", "(Ljava/lang/String;)V", true, init),
    ne!("Ljava/text/StringCharacterIterator;", "first", "()C", true, first),
    ne!("Ljava/text/StringCharacterIterator;", "next", "()C", true, next),
    ne!("Ljava/text/StringCharacterIterator;", "getIndex", "()I", true, get_index),
    ne!("Ljava/text/StringCharacterIterator;", "getEndIndex", "()I", true, get_end_index),
    ne!("Ljava/text/StringCharacterIterator;", "getBeginIndex", "()I", true, get_begin_index),
    ne!("Ljava/text/StringCharacterIterator;", "setIndex", "(I)C", true, character_at),
    ne!("Ljava/text/StringCharacterIterator;", "current", "()C", true, current),
];
