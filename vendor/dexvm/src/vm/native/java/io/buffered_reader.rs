//! java.io.BufferedReader host shim: this VM has no real streaming, so
//! wrapping a Reader just aliases its already-fully-read `Native::Reader`
//! text (the buffer-size parameter is meaningless here and ignored).

use crate::vm::native::*;

fn buffered_reader_init(vm: &mut Vm, args: &[JValue]) -> R {
    let text = match payload(vm, args[1]) {
        Some(Native::Reader(text)) => text.clone(),
        _ => return Err(npe(vm)),
    };
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::Reader(text));
    Ok(JValue::Null)
}

/// The text not read yet.
fn remaining(vm: &mut Vm, reader: JValue) -> Result<&mut String, NatErr> {
    if !matches!(payload(vm, reader), Some(Native::Reader(_))) {
        return Err(npe(vm));
    }
    match payload_mut(vm, reader) {
        Some(Native::Reader(text)) => Ok(text),
        _ => unreachable!("payload checked"),
    }
}

fn read_line(vm: &mut Vm, args: &[JValue]) -> R {
    let text = remaining(vm, args[0])?;
    if text.is_empty() {
        return Ok(JValue::Null);
    }
    let end = text.find(['\n', '\r']).unwrap_or(text.len());
    let line = text[..end].to_string();
    let rest = &text[end..];
    let rest = rest.strip_prefix("\r\n").or(rest.get(1..)).unwrap_or("");
    *text = rest.to_string();
    Ok(new_str(vm, &line))
}

fn read_chars(vm: &mut Vm, args: &[JValue]) -> R {
    let (offset, max) = (int_of(vm, args[2]) as usize, int_of(vm, args[3]).max(0) as usize);
    let text = remaining(vm, args[0])?;
    if text.is_empty() {
        return Ok(JValue::Int(-1));
    }
    let mut units = Vec::new();
    let mut used = 0;
    for c in text.chars() {
        if units.len() + c.len_utf16() > max {
            break;
        }
        units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
        used += c.len_utf8();
    }
    text.drain(..used);
    let count = units.len();
    let Some(Native::Array(ArrayData::Char(target))) = payload_mut(vm, args[1]) else {
        return Err(npe(vm));
    };
    match target.get_mut(offset..offset + count) {
        Some(target) => target.copy_from_slice(&units),
        None => return Err(aioobe(vm, (offset + count) as i32, 0)),
    }
    Ok(JValue::Int(count as i32))
}

fn close(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Ljava/io/BufferedReader;", "readLine", "()Ljava/lang/String;", true, read_line),
    ne!("Ljava/io/Reader;", "read", "([CII)I", true, read_chars),
    ne!("Ljava/io/Reader;", "close", "()V", true, close),
    ne!(
        "Ljava/io/BufferedReader;",
        "<init>",
        "(Ljava/io/Reader;)V",
        true,
        buffered_reader_init
    ),
    ne!(
        "Ljava/io/BufferedReader;",
        "<init>",
        "(Ljava/io/Reader;I)V",
        true,
        buffered_reader_init
    ),
];
