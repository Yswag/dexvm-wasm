//! kotlinx.serialization.protobuf support.
//!
//! Implements enough of the protobuf wire format plus the
//! `ProtoBuf` / decoder shim surface to run plugin-generated serializers
//! from keiyoushi extension APKs (e.g. M+), following the same approach as
//! the JSON pipeline in `serialization.rs`: the host parses the wire bytes,
//! then drives the APK's own generated serializer bytecode through a shim
//! decoder (`Lkotlinx/serialization/protobuf/ProtoDecoder;`).
//!
//! Field numbers are recovered from `@ProtoNumber` annotation objects the
//! guest pushed onto its serial descriptors via `pushAnnotation`.

use super::*;
use crate::vm::object::WireValue;

pub(crate) type PR = Result<JValue, NatErr>;

// ---------------------------------------------------------------------------
// wire format parsing
// ---------------------------------------------------------------------------

/// Parses a protobuf message into `(field number, value)` pairs in wire order.
pub(crate) fn parse_wire(bytes: &[u8]) -> Result<Vec<(u32, WireValue)>, String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let (key, n) = read_varint(bytes, i).ok_or_else(|| "truncated tag".to_string())?;
        i += n;
        let field = (key >> 3) as u32;
        let wtype = (key & 7) as u8;
        if field == 0 {
            return Err("invalid field number 0".into());
        }
        let value = match wtype {
            0 => {
                let (v, n) =
                    read_varint(bytes, i).ok_or_else(|| "truncated varint".to_string())?;
                i += n;
                WireValue::Varint(v as i64)
            }
            1 => {
                if i + 8 > bytes.len() {
                    return Err("truncated fixed64".into());
                }
                let mut b = [0u8; 8];
                b.copy_from_slice(&bytes[i..i + 8]);
                i += 8;
                WireValue::Fixed64(u64::from_le_bytes(b))
            }
            2 => {
                let (len, n) =
                    read_varint(bytes, i).ok_or_else(|| "truncated length".to_string())?;
                i += n;
                let len = len as usize;
                if i + len > bytes.len() {
                    return Err("truncated length-delimited data".into());
                }
                let v = bytes[i..i + len].to_vec();
                i += len;
                WireValue::Bytes(v)
            }
            5 => {
                if i + 4 > bytes.len() {
                    return Err("truncated fixed32".into());
                }
                let mut b = [0u8; 4];
                b.copy_from_slice(&bytes[i..i + 4]);
                i += 4;
                WireValue::Fixed32(u32::from_le_bytes(b))
            }
            other => return Err(format!("unsupported wire type {other}")),
        };
        out.push((field, value));
    }
    Ok(out)
}

/// Reads one base-128 varint; returns (value, bytes consumed).
fn read_varint(bytes: &[u8], start: usize) -> Option<(u64, usize)> {
    let mut result = 0u64;
    let mut shift = 0u32;
    let mut i = start;
    loop {
        let b = *bytes.get(i)?;
        result |= ((b & 0x7f) as u64) << shift;
        i += 1;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
        if shift >= 70 {
            return None;
        }
    }
    Some((result, i - start))
}

// ---------------------------------------------------------------------------
// descriptor helpers (field number <-> element index via @ProtoNumber)
// ---------------------------------------------------------------------------

/// Reads the proto field number of an `@ProtoNumber` annotation object.
/// The annotation is a guest class whose `<init>(I)` stores the number into
/// its only int field; scan the instance fields for it.
fn anno_field_number(vm: &Vm, anno: JValue) -> Option<i32> {
    let JValue::Obj(id) = anno else {
        return None;
    };
    let obj = vm.arena.get(id)?;
    for f in &obj.fields {
        if let JValue::Int(v) = f {
            return Some(*v);
        }
    }
    None
}

/// Maps a wire field number to a descriptor element index:
/// 1. exact match against an `@ProtoNumber` annotation on the element,
/// 2. otherwise the protobuf default numbering (`index + 1`) for elements
///    without any annotation,
/// 3. otherwise `None` (unknown field — skipped by the decoder).
fn field_index_for(vm: &Vm, descriptor: JValue, field_no: u32) -> Option<i32> {
    let Some(Native::SerialDescriptor {
        elements,
        element_annotations,
        ..
    }) = payload(vm, descriptor)
    else {
        if crate::vm::trace_enabled() {
            eprintln!("PROTO map f{field_no}: no SerialDescriptor payload");
        }
        return Some((field_no as i32) - 1);
    };

    if crate::vm::trace_enabled() {
        let name = match payload(vm, descriptor) {
            Some(Native::SerialDescriptor { name, .. }) => name.clone(),
            _ => String::new(),
        };
        eprintln!(
            "PROTO map f{field_no}: descriptor name={name:?} elements={} annotations={}",
            elements.len(),
            element_annotations.len()
        );
        for (i, annos) in element_annotations.iter().enumerate() {
            let nums: Vec<String> = annos
                .iter()
                .map(|&a| format!("{:?}", anno_field_number(vm, a)))
                .collect();
            eprintln!("PROTO   elem{i} annos=[{}]", nums.join(","));
        }
    }

    for (i, annos) in element_annotations.iter().enumerate() {
        for &anno in annos {
            if let Some(num) = anno_field_number(vm, anno) {
                if num >= 0 && num as u32 == field_no {
                    return Some(i as i32);
                }
            }
        }
    }

    // Default numbering applies to un-annotated elements only.
    let idx = (field_no as i32) - 1;
    if idx >= 0
        && (idx as usize) < elements.len()
        && element_annotations
            .get(idx as usize)
            .is_some_and(|a| a.is_empty())
    {
        return Some(idx);
    }
    None
}

// ---------------------------------------------------------------------------
// decoder payload plumbing
// ---------------------------------------------------------------------------

/// Immutable view of the decoder's wire state.
fn dec_state(vm: &Vm, decoder: JValue) -> Option<(Vec<(u32, WireValue)>, usize)> {
    match payload(vm, decoder) {
        Some(Native::ProtoDecoder { fields, cursor, .. }) => Some((fields.clone(), *cursor)),
        _ => None,
    }
}

/// Mutable cursor access.
fn dec_cursor(vm: &mut Vm, decoder: JValue) -> Option<&mut usize> {
    match payload_mut(vm, decoder) {
        Some(Native::ProtoDecoder { cursor, .. }) => Some(cursor),
        _ => None,
    }
}

/// Takes the pending (field number, value) pair — the one consumed by the
/// last `decodeElementIndex` call — for use by an element decode method.
fn take_current(vm: &mut Vm, decoder: JValue) -> Option<(u32, WireValue)> {
    match payload_mut(vm, decoder) {
        Some(Native::ProtoDecoder {
            cur_field,
            cur_val,
            ..
        }) => {
            let field = (*cur_field)?;
            let value = cur_val.take()?;
            Some((field, value))
        }
        _ => None,
    }
}

/// Peeks the current value without consuming it.
fn peek_current(vm: &Vm, decoder: JValue) -> Option<(u32, WireValue)> {
    match payload(vm, decoder) {
        Some(Native::ProtoDecoder {
            cur_field,
            cur_val,
            ..
        }) => {
            let field = (*cur_field)?;
            let value = cur_val.clone()?;
            Some((field, value))
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// value conversions (wire value -> JVM value)
// ---------------------------------------------------------------------------

fn wire_to_int(v: &WireValue) -> i32 {
    match v {
        WireValue::Varint(i) => *i as i32,
        WireValue::Fixed32(u) => *u as i32,
        WireValue::Fixed64(b) => *b as i32,
        WireValue::Bytes(_) => 0,
    }
}

fn wire_to_long(v: &WireValue) -> i64 {
    match v {
        WireValue::Varint(i) => *i,
        WireValue::Fixed32(u) => *u as i64,
        WireValue::Fixed64(b) => *b as i64,
        WireValue::Bytes(_) => 0,
    }
}

fn wire_to_bool(v: &WireValue) -> bool {
    match v {
        WireValue::Varint(i) => *i != 0,
        _ => false,
    }
}

fn wire_to_float(v: &WireValue) -> f32 {
    match v {
        WireValue::Fixed32(u) => f32::from_bits(*u),
        WireValue::Varint(i) => *i as f32,
        _ => 0.0,
    }
}

fn wire_to_double(v: &WireValue) -> f64 {
    match v {
        WireValue::Fixed64(b) => f64::from_bits(*b),
        WireValue::Fixed32(b) => f64::from(f32::from_bits(*b)),
        WireValue::Varint(i) => *i as f64,
        _ => 0.0,
    }
}

// ---------------------------------------------------------------------------
// CompositeDecoder natives (class Lkotlinx/serialization/protobuf/ProtoDecoder;)
// ---------------------------------------------------------------------------

/// `Decoder.beginStructure(descriptor)` — the same host decoder serves as
/// the composite decoder for this nesting level.
pub(crate) fn p_begin_structure(_vm: &mut Vm, args: &[JValue]) -> PR {
    Ok(args[0])
}

/// `CompositeDecoder.decodeSequentially()` — protobuf decodes by walking
/// wire tags, so generated serializers must use the element-index loop.
pub(crate) fn p_decode_sequentially(_vm: &mut Vm, _args: &[JValue]) -> PR {
    Ok(JValue::Int(0))
}

/// `CompositeDecoder.decodeElementIndex(descriptor)` — consumes the next
/// wire tag and returns the matching descriptor index (or -1 when done).
/// Unknown field numbers are skipped, mirroring kotlinx-protobuf's default
/// behaviour of ignoring unannotated/unknown fields.
pub(crate) fn p_decode_element_index(vm: &mut Vm, args: &[JValue]) -> PR {
    let descriptor = args[1];
    loop {
        let Some((fields, cursor)) = dec_state(vm, args[0]) else {
            return Err(npe(vm));
        };
        if cursor >= fields.len() {
            return Ok(JValue::Int(-1));
        }
        let (field_no, value) = fields[cursor].clone();
        match field_index_for(vm, descriptor, field_no) {
            Some(index) => {
                if let Some(cursor) = dec_cursor(vm, args[0]) {
                    *cursor += 1;
                }
                // Stash the consumed entry for the element decode call that
                // immediately follows.
                if let Some(Native::ProtoDecoder {
                    cur_field,
                    cur_val,
                    ..
                }) = payload_mut(vm, args[0])
                {
                    *cur_field = Some(field_no);
                    *cur_val = Some(value.clone());
                }
                if crate::vm::trace_enabled() {
                    let desc = match &value {
                        WireValue::Varint(i) => format!("varint({i})"),
                        WireValue::Fixed32(u) => format!("fixed32({u})"),
                        WireValue::Fixed64(b) => format!("fixed64({b})"),
                        WireValue::Bytes(b) => format!(
                            "bytes[{}] {:?}",
                            b.len(),
                            String::from_utf8_lossy(b)
                        ),
                    };
                    eprintln!(
                        "PROTO decodeElementIndex field={field_no} -> idx={index} {desc}"
                    );
                }
                return Ok(JValue::Int(index));
            }
            None => {
                // Unknown field: skip it and keep scanning.
                if crate::vm::trace_enabled() {
                    eprintln!("PROTO decodeElementIndex SKIP unknown field {field_no}");
                }
                if let Some(cursor) = dec_cursor(vm, args[0]) {
                    *cursor += 1;
                }
            }
        }
    }
}

fn p_decode_int_element(vm: &mut Vm, args: &[JValue]) -> PR {
    let Some((f, v)) = take_current(vm, args[0]) else {
        return Err(npe(vm));
    };
    let r = wire_to_int(&v);
    if crate::vm::trace_enabled() {
        eprintln!("PROTO int f{f} = {r}");
    }
    Ok(JValue::Int(r))
}

fn p_decode_long_element(vm: &mut Vm, args: &[JValue]) -> PR {
    let Some((_, v)) = take_current(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Long(wire_to_long(&v)))
}

fn p_decode_boolean_element(vm: &mut Vm, args: &[JValue]) -> PR {
    if crate::vm::trace_enabled() {
        eprintln!("PROTO bool element");
    }
    let Some((_, v)) = take_current(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Int(i32::from(wire_to_bool(&v))))
}

fn p_decode_float_element(vm: &mut Vm, args: &[JValue]) -> PR {
    let Some((_, v)) = take_current(vm, args[0]) else {
        return Err(npe(vm));
    };
    let f = wire_to_float(&v);
    Ok(JValue::Float(f))
}

fn p_decode_double_element(vm: &mut Vm, args: &[JValue]) -> PR {
    let Some((_, v)) = take_current(vm, args[0]) else {
        return Err(npe(vm));
    };
    let d = wire_to_double(&v);
    Ok(JValue::Double(d))
}

fn p_decode_string_element(vm: &mut Vm, args: &[JValue]) -> PR {
    let Some((f, v)) = take_current(vm, args[0]) else {
        return Err(npe(vm));
    };
    match v {
        WireValue::Bytes(b) => {
            let s = String::from_utf8_lossy(&b).into_owned();
            if crate::vm::trace_enabled() {
                eprintln!("PROTO string f{f} = {s:?}");
            }
            Ok(new_str(vm, &s))
        }
        WireValue::Varint(_) => Err(npe(vm)),
        _ => Ok(new_str(vm, "")),
    }
}

fn p_decode_bytes_element(vm: &mut Vm, args: &[JValue]) -> PR {
    let Some((_, v)) = take_current(vm, args[0]) else {
        return Err(npe(vm));
    };
    match v {
        WireValue::Bytes(b) => alloc_arr(vm, "B", b.len(), move || {
            ArrayData::Byte(b.into_iter().map(|x| x as i8).collect())
        }),
        _ => Err(npe(vm)),
    }
}

/// `CompositeDecoder.endStructure(descriptor)` — nothing to clean up; the
/// decoder state dies with the shim object.
pub(crate) fn p_end_structure(_vm: &mut Vm, _args: &[JValue]) -> PR {
    Ok(JValue::Null)
}

// ---------------------------------------------------------------------------
// nested values: messages, lists, primitives
// ---------------------------------------------------------------------------

/// Allocates a child decoder over an embedded message's bytes.
fn proto_child_decoder(vm: &mut Vm, bytes: Vec<u8>) -> PR {
    let fields = parse_wire(&bytes).map_err(|e| {
        let _ = e;
        npe(vm)
    })?;
    alloc(
        vm,
        "Lkotlinx/serialization/protobuf/ProtoDecoder;",
        Native::ProtoDecoder {
            fields,
            cursor: 0,
            cur_field: None,
            cur_val: None,
        },
    )
}

/// Public entry used by `ArrayListSerializer.deserialize` when the decoder
/// is a protobuf decoder: consumes the repeated field's consecutive entries.
pub(crate) fn proto_list_deserialize(
    vm: &mut Vm,
    decoder: JValue,
    child_serializer: JValue,
) -> PR {
    proto_list_deserialize_inner(vm, decoder, child_serializer)
}

/// Decodes a repeated field: consumes the pending value plus every
/// consecutive wire entry with the same field number, decoding each through
/// `child_serializer`, and returns a java.util.ArrayList.
fn proto_list_deserialize_inner(
    vm: &mut Vm,
    decoder: JValue,
    child_serializer: JValue,
) -> PR {
    let (field_no, first) = peek_current(vm, decoder).ok_or_else(|| npe(vm))?;

    let mut items: Vec<WireValue> = vec![first];
    let total = fields_len(vm, decoder);
    loop {
        let cursor = match dec_cursor(vm, decoder) {
            Some(c) => *c,
            None => break,
        };
        if cursor >= total {
            break;
        }
        match fields_at(vm, decoder, cursor) {
            Some((f, v)) if f == field_no => {
                items.push(v);
                if let Some(c) = dec_cursor(vm, decoder) {
                    *c += 1;
                }
            }
            _ => break,
        }
    }

    let mut out: Vec<JValue> = Vec::with_capacity(items.len());
    for v in &items {
        out.push(wire_value_as(vm, v, child_serializer)?);
    }
    alloc(vm, "Ljava/util/ArrayList;", Native::List(out))
}

fn fields_len(vm: &Vm, decoder: JValue) -> usize {
    match payload(vm, decoder) {
        Some(Native::ProtoDecoder { fields, .. }) => fields.len(),
        _ => 0,
    }
}

fn fields_at(vm: &Vm, decoder: JValue, index: usize) -> Option<(u32, WireValue)> {
    match payload(vm, decoder) {
        Some(Native::ProtoDecoder { fields, .. }) => fields.get(index).cloned(),
        _ => None,
    }
}

/// Converts one wire value into a JVM value using the given child serializer:
/// builtins are converted directly; message serializers recurse.
fn wire_value_as(vm: &mut Vm, v: &WireValue, serializer: JValue) -> PR {
    match payload(vm, serializer) {
        Some(Native::PrimitiveSerializer(kind)) => {
            let kind = *kind;
            let is_bool = vm
                .class_desc_str(obj_class(vm, serializer.as_obj()))
                .contains("BooleanSerializer");
            // The value becomes a list element or a nullable property: boxed.
            return match kind {
                PrimitiveSerializerKind::String => match v {
                    WireValue::Bytes(b) => Ok(new_str(vm, &String::from_utf8_lossy(b))),
                    _ => Ok(new_str(vm, "")),
                },
                PrimitiveSerializerKind::Instant => match v {
                    WireValue::Bytes(b) => {
                        let text = String::from_utf8_lossy(b).into_owned();
                        decode_instant(vm, &text)
                    }
                    _ => Err(npe(vm)),
                },
                PrimitiveSerializerKind::Int if is_bool => {
                    let value = Native::BoolBox(wire_to_int(v) != 0);
                    boxed(vm, "Ljava/lang/Boolean;", value)
                }
                PrimitiveSerializerKind::Int => {
                    boxed(vm, "Ljava/lang/Integer;", Native::IntBox(wire_to_int(v)))
                }
                PrimitiveSerializerKind::Long => {
                    boxed(vm, "Ljava/lang/Long;", Native::LongBox(wire_to_long(v)))
                }
                PrimitiveSerializerKind::Float => {
                    let value = Native::FloatBox(wire_to_double(v) as f32);
                    boxed(vm, "Ljava/lang/Float;", value)
                }
                PrimitiveSerializerKind::Double => {
                    boxed(vm, "Ljava/lang/Double;", Native::DoubleBox(wire_to_double(v)))
                }
            };
        }
        _ => {}
    }

    // Message-typed field: hand the embedded bytes to the child serializer.
    let bytes = match v {
        WireValue::Bytes(b) => b.clone(),
        _ => return Err(npe(vm)),
    };
    let child_decoder = proto_child_decoder(vm, bytes)?;
    invoke_deserialize(vm, serializer, child_decoder)
}

/// `CompositeDecoder.decodeSerializableElement(descriptor, index,
/// serializer, previous)` for protobuf.
pub(crate) fn p_decode_serializable_element(vm: &mut Vm, args: &[JValue]) -> PR {
    let serializer = args[3];

    if crate::vm::trace_enabled() {
        let kind = match payload(vm, serializer) {
            Some(Native::ArrayListSerializer { .. }) => "list",
            Some(Native::PrimitiveSerializer(_)) => "primitive",
            Some(Native::JsonElementSerializer) => "jsonelement",
            _ => "message/other",
        };
        eprintln!("PROTO serializable element kind={kind}");
    }

    // Repeated field driven by ArrayListSerializer: consume all consecutive
    // entries sharing the pending field number.
    if matches!(payload(vm, serializer), Some(Native::ArrayListSerializer { .. })) {
        return proto_list_deserialize_inner(vm, args[0], {
            match payload(vm, serializer) {
                Some(Native::ArrayListSerializer { child }) => *child,
                _ => return Err(npe(vm)),
            }
        });
    }

    // Scalar builtin: convert the pending value directly.
    if matches!(
        payload(vm, serializer),
        Some(Native::PrimitiveSerializer(_))
    ) {
        let Some((_, v)) = take_current(vm, args[0]) else {
            return Err(npe(vm));
        };
        return wire_value_as(vm, &v, serializer);
    }

    // Message-typed field: recurse with a child decoder over its bytes.
    let Some((_, v)) = take_current(vm, args[0]) else {
        return Err(npe(vm));
    };
    let bytes = match v {
        WireValue::Bytes(b) => b,
        _ => return Err(npe(vm)),
    };
    let child_decoder = proto_child_decoder(vm, bytes)?;
    invoke_deserialize(vm, serializer, child_decoder)
}

// ---------------------------------------------------------------------------
// okio BufferedSource entry points
// ---------------------------------------------------------------------------

/// Reads the unread bytes of any Source-shaped payload (mirrors okio.rs's
/// private helper).
fn buffered_bytes_of(vm: &Vm, v: JValue) -> Option<Vec<u8>> {
    match payload(vm, v) {
        Some(Native::OkioBuf { bytes, pos }) => Some(bytes[*pos..].to_vec()),
        Some(Native::ByteArrayInputStream { bytes, pos }) => Some(bytes[*pos..].to_vec()),
        _ => bytes_of(vm, v),
    }
}

/// Extension form: `(format, serializer, source)`.
pub(crate) fn pb_decode_buffered_source_static(vm: &mut Vm, args: &[JValue]) -> PR {
    let mut data: Option<Vec<u8>> = None;
    let mut serializer: Option<JValue> = None;
    for v in args {
        if serializer.is_none() {
            // First non-source object arg is the serializer.
            if buffered_bytes_of(vm, *v).is_none() {
                if let JValue::Obj(_) = v {
                    serializer = Some(*v);
                    continue;
                }
            }
        }
        if data.is_none() {
            if let Some(b) = buffered_bytes_of(vm, *v) {
                data = Some(b);
            }
        }
    }

    let Some(data) = data else {
        return Err(npe(vm));
    };
    let Some(serializer) = serializer else {
        return Err(nat_fatal(JvmError::Resolution(
            "decodeFromBufferedSource: no serializer".into(),
        )));
    };

    let fields =
        parse_wire(&data).map_err(|e| iae(vm, format!("invalid protobuf: {e}")))?;
    let decoder = alloc(
        vm,
        "Lkotlinx/serialization/protobuf/ProtoDecoder;",
        Native::ProtoDecoder {
            fields,
            cursor: 0,
            cur_field: None,
            cur_val: None,
        },
    )?;
    invoke_deserialize(vm, serializer, decoder)
}

/// Instance form on ProtoBuf/Companion: `(this, serializer, source)`.
pub(crate) fn pb_decode_buffered_source_instance(vm: &mut Vm, args: &[JValue]) -> PR {
    pb_decode_buffered_source_static(vm, args)
}

// ---------------------------------------------------------------------------
// ProtoBuf entry points
// ---------------------------------------------------------------------------

/// Shared implementation: locate the byte payload and the serializer among
/// the arguments (handles instance, companion and `$default` synthetic call
/// shapes), then run the guest serializer over a fresh decoder.
///
/// Serializer selection rule: the first object argument whose payload is
/// NOT `Opaque` — receivers (`ProtoBuf`/companion shims) carry `Opaque`,
/// while guest-generated serializers have none. Byte payloads are matched
/// separately.
fn pb_decode(vm: &mut Vm, args: &[JValue]) -> PR {
    let mut bytes: Option<Vec<u8>> = None;
    let mut serializer: Option<JValue> = None;

    for v in args {
        if let Some(b) = bytes_of(vm, *v) {
            if !b.is_empty() && bytes.is_none() {
                bytes = Some(b);
            }
            continue;
        }
        if serializer.is_none() {
            if let JValue::Obj(o) = v {
                let opaque = vm
                    .arena
                    .get(*o)
                    .and_then(|obj| obj.native.as_ref())
                    .is_some_and(|n| matches!(n, Native::Opaque));
                if !opaque {
                    serializer = Some(*v);
                }
            }
        }
    }

    let Some(data) = bytes else {
        return Err(npe(vm));
    };
    let Some(serializer) = serializer else {
        return Err(nat_fatal(JvmError::Resolution(
            "ProtoBuf.decodeFromByteArray: no serializer".into(),
        )));
    };

    if let Some(Native::ArrayListSerializer { child }) = payload(vm, serializer) {
        let child = *child;
        return decode_root_list(vm, &data, child);
    }

    let fields = parse_wire(&data).map_err(|e| iae(vm, format!("invalid protobuf: {e}")))?;
    if crate::vm::trace_enabled() {
        eprintln!(
            "PROTO pb_decode data_len={} fields={} ser_class={}",
            data.len(),
            fields.len(),
            match payload(vm, serializer) {
                _ => String::new(),
            }
        );
        for (f, v) in &fields {
            let desc = match v {
                WireValue::Varint(i) => format!("varint({i})"),
                WireValue::Fixed32(u) => format!("fixed32({u})"),
                WireValue::Fixed64(b) => format!("fixed64({b})"),
                WireValue::Bytes(b) => {
                    format!("bytes[{}]", b.len())
                }
            };
            eprintln!("PROTO   field {f}: {desc}");
        }
    }
    let decoder = alloc(
        vm,
        "Lkotlinx/serialization/protobuf/ProtoDecoder;",
        Native::ProtoDecoder {
            fields,
            cursor: 0,
            cur_field: None,
            cur_val: None,
        },
    )?;

    invoke_deserialize(vm, serializer, decoder)
}

/// A list that is not a field: its size, then the elements without tags.
fn decode_root_list(vm: &mut Vm, data: &[u8], child: JValue) -> PR {
    let wire_type = match payload(vm, child) {
        Some(Native::EnumSerializer { .. }) => 0,
        Some(Native::PrimitiveSerializer(kind)) => match kind {
            PrimitiveSerializerKind::Int | PrimitiveSerializerKind::Long => 0,
            PrimitiveSerializerKind::Double => 1,
            PrimitiveSerializerKind::Float => 5,
            _ => 2,
        },
        _ => 2,
    };
    let Some((size, start)) = read_varint(data, 0) else {
        return list_alloc(vm, Vec::new());
    };
    // Tag the elements to read them like a repeated field.
    let mut tagged = Vec::with_capacity(data.len() * 2);
    let mut at = start;
    for _ in 0..size {
        let end = match wire_type {
            1 => Some(at + 8),
            5 => Some(at + 4),
            0 => read_varint(data, at).map(|(_, used)| at + used),
            _ => read_varint(data, at).map(|(length, used)| at + used + length as usize),
        };
        let Some(element) = end.and_then(|end| data.get(at..end)) else {
            return Err(iae(vm, "invalid protobuf: unexpected end of input"));
        };
        push_tag(&mut tagged, 1, wire_type);
        tagged.extend_from_slice(element);
        at += element.len();
    }
    let fields = parse_wire(&tagged).map_err(|e| iae(vm, format!("invalid protobuf: {e}")))?;
    let mut items = Vec::with_capacity(fields.len());
    for (_, value) in &fields {
        items.push(wire_value_as(vm, value, child)?);
    }
    list_alloc(vm, items)
}

/// Instance form: `(this, serializer, bytes)`.
pub(crate) fn pb_decode_instance(vm: &mut Vm, args: &[JValue]) -> PR {
    pb_decode(vm, args)
}

/// Companion/static form: `(serializer, bytes)`.
pub(crate) fn pb_decode_static(vm: &mut Vm, args: &[JValue]) -> PR {
    pb_decode(vm, args)
}

// ---------------------------------------------------------------------------
// encoder
// ---------------------------------------------------------------------------

fn push_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn push_tag(out: &mut Vec<u8>, field: u32, wire_type: u8) {
    push_varint(out, u64::from(field) << 3 | u64::from(wire_type));
}

fn push_delimited(out: &mut Vec<u8>, field: u32, bytes: &[u8]) {
    push_tag(out, field, 2);
    push_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

/// The field number of an element: its `@ProtoNumber`, else its position.
fn field_number_of(vm: &Vm, descriptor: JValue, index: i32) -> u32 {
    let annotated = match payload(vm, descriptor) {
        Some(Native::SerialDescriptor {
            element_annotations,
            ..
        }) => element_annotations
            .get(index as usize)
            .and_then(|annotations| annotations.iter().find_map(|a| anno_field_number(vm, *a))),
        _ => None,
    };
    annotated.unwrap_or(index + 1) as u32
}

/// `@ProtoType`: `SIGNED` is zigzag and `FIXED` fixed width.
fn integer_type_of(vm: &mut Vm, descriptor: JValue, index: i32) -> Result<i32, NatErr> {
    let annotations = match payload(vm, descriptor) {
        Some(Native::SerialDescriptor {
            element_annotations,
            ..
        }) => element_annotations.get(index as usize).cloned(),
        _ => None,
    };
    let marker = vm
        .ensure_class_by_desc("Lkotlinx/serialization/protobuf/ProtoType;")
        .map_err(nat_fatal)?;
    for annotation in annotations.unwrap_or_default() {
        let class = obj_class(vm, annotation.as_obj());
        if vm.is_assignable(class, marker).map_err(nat_fatal)? {
            let sig = "()Lkotlinx/serialization/protobuf/ProtoIntegerType;";
            let kind = inv_virt(vm, annotation, "type", sig, &[])?;
            if let Some(Native::Enum { ordinal, .. }) = payload(vm, kind) {
                return Ok(*ordinal);
            }
        }
    }
    Ok(0)
}

fn encoder_append(vm: &mut Vm, encoder: JValue, bytes: &[u8]) -> PR {
    match payload_mut(vm, encoder) {
        Some(Native::ProtoEncoder(out)) => {
            out.extend_from_slice(bytes);
            Ok(JValue::Null)
        }
        _ => Err(npe(vm)),
    }
}

fn e_begin_structure(_vm: &mut Vm, args: &[JValue]) -> PR {
    Ok(args[0])
}

fn e_end_structure(_vm: &mut Vm, _args: &[JValue]) -> PR {
    Ok(JValue::Null)
}

/// `encodeDefaults` is false in the default `ProtoBuf`.
fn e_should_encode_default(_vm: &mut Vm, _args: &[JValue]) -> PR {
    Ok(JValue::Int(0))
}

fn encode_integer(vm: &mut Vm, args: &[JValue], value: i64, wide: bool) -> PR {
    let field = field_number_of(vm, args[1], int_of(vm, args[2]));
    let kind = integer_type_of(vm, args[1], int_of(vm, args[2]))?;
    let mut out = Vec::new();
    match (kind, wide) {
        (2, true) => {
            push_tag(&mut out, field, 1);
            out.extend_from_slice(&value.to_le_bytes());
        }
        (2, false) => {
            push_tag(&mut out, field, 5);
            out.extend_from_slice(&(value as i32).to_le_bytes());
        }
        (kind, _) => {
            push_tag(&mut out, field, 0);
            let zigzag = ((value << 1) ^ (value >> 63)) as u64;
            push_varint(&mut out, if kind == 1 { zigzag } else { value as u64 });
        }
    }
    encoder_append(vm, args[0], &out)
}

fn e_encode_int(vm: &mut Vm, args: &[JValue]) -> PR {
    let value = i64::from(int_of(vm, args[3]));
    encode_integer(vm, args, value, false)
}

fn e_encode_long(vm: &mut Vm, args: &[JValue]) -> PR {
    let value = long_of(vm, args[3]);
    encode_integer(vm, args, value, true)
}

fn e_encode_boolean(vm: &mut Vm, args: &[JValue]) -> PR {
    let mut out = Vec::new();
    push_tag(&mut out, field_number_of(vm, args[1], int_of(vm, args[2])), 0);
    out.push(u8::from(bool_of(vm, args[3])));
    encoder_append(vm, args[0], &out)
}

fn e_encode_float(vm: &mut Vm, args: &[JValue]) -> PR {
    let mut out = Vec::new();
    push_tag(&mut out, field_number_of(vm, args[1], int_of(vm, args[2])), 5);
    out.extend_from_slice(&float_of(vm, args[3]).to_le_bytes());
    encoder_append(vm, args[0], &out)
}

fn e_encode_double(vm: &mut Vm, args: &[JValue]) -> PR {
    let mut out = Vec::new();
    push_tag(&mut out, field_number_of(vm, args[1], int_of(vm, args[2])), 1);
    out.extend_from_slice(&double_of(vm, args[3]).to_le_bytes());
    encoder_append(vm, args[0], &out)
}

fn e_encode_string(vm: &mut Vm, args: &[JValue]) -> PR {
    let value = jstr(vm, args[3])?;
    let mut out = Vec::new();
    let field = field_number_of(vm, args[1], int_of(vm, args[2]));
    push_delimited(&mut out, field, value.as_bytes());
    encoder_append(vm, args[0], &out)
}

fn e_encode_serializable(vm: &mut Vm, args: &[JValue]) -> PR {
    let mut out = Vec::new();
    let field = field_number_of(vm, args[1], int_of(vm, args[2]));
    push_field(vm, &mut out, field, args[3], args[4])?;
    encoder_append(vm, args[0], &out)
}

/// Writes one field; a list is a repeated field, a map a list of entries, and
/// null is an absent field.
fn push_field(
    vm: &mut Vm,
    out: &mut Vec<u8>,
    field: u32,
    serializer: JValue,
    value: JValue,
) -> Result<(), NatErr> {
    if value.is_null_ref() {
        return Ok(());
    }
    if let Some(bytes) = bytes_of(vm, value) {
        push_delimited(out, field, &bytes);
        return Ok(());
    }
    match payload(vm, serializer) {
        Some(Native::NullableSerializer { inner }) => {
            let inner = *inner;
            push_field(vm, out, field, inner, value)
        }
        Some(Native::ArrayListSerializer { child }) => {
            let child = *child;
            for item in coll_elems(vm, value)? {
                push_field(vm, out, field, child, item)?;
            }
            Ok(())
        }
        Some(Native::LinkedHashMapSerializer { key, value: values }) => {
            let (keys, values) = (*key, *values);
            for (key, value) in map_pairs(vm, value)? {
                let mut entry = Vec::new();
                push_field(vm, &mut entry, 1, keys, key)?;
                push_field(vm, &mut entry, 2, values, value)?;
                push_delimited(out, field, &entry);
            }
            Ok(())
        }
        Some(Native::EnumSerializer { values, .. }) => {
            let index = values.iter().position(|constant| *constant == value);
            push_tag(out, field, 0);
            push_varint(out, index.unwrap_or(0) as u64);
            Ok(())
        }
        Some(Native::PrimitiveSerializer(kind)) => {
            match kind {
                PrimitiveSerializerKind::String | PrimitiveSerializerKind::Instant => {
                    let text = to_string_of(vm, value)?;
                    push_delimited(out, field, text.as_bytes());
                }
                // Booleans share the kind of integers.
                PrimitiveSerializerKind::Int | PrimitiveSerializerKind::Long => {
                    push_tag(out, field, 0);
                    let number = match payload(vm, value) {
                        Some(Native::BoolBox(b)) => i64::from(*b),
                        _ => long_of(vm, value),
                    };
                    push_varint(out, number as u64);
                }
                PrimitiveSerializerKind::Float => {
                    push_tag(out, field, 5);
                    out.extend_from_slice(&float_of(vm, value).to_le_bytes());
                }
                PrimitiveSerializerKind::Double => {
                    push_tag(out, field, 1);
                    out.extend_from_slice(&double_of(vm, value).to_le_bytes());
                }
            }
            Ok(())
        }
        _ => {
            let message = encode_message(vm, serializer, value)?;
            push_delimited(out, field, &message);
            Ok(())
        }
    }
}

fn encode_message(vm: &mut Vm, serializer: JValue, value: JValue) -> Result<Vec<u8>, NatErr> {
    let encoder = alloc(vm, PROTO_ENCODER, Native::ProtoEncoder(Vec::new()))?;
    let sig = "(Lkotlinx/serialization/encoding/Encoder;Ljava/lang/Object;)V";
    inv_virt(vm, serializer, "serialize", sig, &[encoder, value])?;
    match payload_mut(vm, encoder) {
        Some(Native::ProtoEncoder(bytes)) => Ok(std::mem::take(bytes)),
        _ => Err(npe(vm)),
    }
}

fn pb_encode(vm: &mut Vm, args: &[JValue]) -> PR {
    let bytes = match payload(vm, args[1]) {
        Some(Native::ArrayListSerializer { child }) => {
            let child = *child;
            let items = coll_elems(vm, args[2])?;
            let mut bytes = Vec::new();
            push_varint(&mut bytes, items.len() as u64);
            for item in items {
                let mut field = Vec::new();
                push_field(vm, &mut field, 1, child, item)?;
                // Without the tag, one byte.
                bytes.extend_from_slice(field.get(1..).unwrap_or(&[]));
            }
            bytes
        }
        _ => encode_message(vm, args[1], args[2])?,
    };
    let bytes: Vec<i8> = bytes.into_iter().map(|b| b as i8).collect();
    alloc_arr(vm, "B", bytes.len(), move || ArrayData::Byte(bytes))
}

// ---------------------------------------------------------------------------
// native table
// ---------------------------------------------------------------------------

pub(crate) const PROTO_ENCODER: &str = "Lkotlinx/serialization/protobuf/ProtoEncoder;";
pub(crate) const PROTO_DECODER: &str = "Lkotlinx/serialization/protobuf/ProtoDecoder;";
pub(crate) const PROTO_BUF: &str = "Lkotlinx/serialization/protobuf/ProtoBuf;";

pub(crate) static PROTO_TABLE: &[NativeEntry] = &[
    ne!(PROTO_ENCODER, "beginStructure", "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/CompositeEncoder;", true, e_begin_structure),
    ne!(PROTO_ENCODER, "endStructure", "(Lkotlinx/serialization/descriptors/SerialDescriptor;)V", true, e_end_structure),
    ne!(PROTO_ENCODER, "shouldEncodeElementDefault", "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Z", true, e_should_encode_default),
    ne!(PROTO_ENCODER, "encodeIntElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;II)V", true, e_encode_int),
    ne!(PROTO_ENCODER, "encodeLongElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;IJ)V", true, e_encode_long),
    ne!(PROTO_ENCODER, "encodeBooleanElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;IZ)V", true, e_encode_boolean),
    ne!(PROTO_ENCODER, "encodeFloatElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;IF)V", true, e_encode_float),
    ne!(PROTO_ENCODER, "encodeDoubleElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;ID)V", true, e_encode_double),
    ne!(PROTO_ENCODER, "encodeStringElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILjava/lang/String;)V", true, e_encode_string),
    ne!(PROTO_ENCODER, "encodeSerializableElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)V", true, e_encode_serializable),
    ne!(PROTO_ENCODER, "encodeNullableSerializableElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)V", true, e_encode_serializable),
    ne!(
        PROTO_DECODER,
        "beginStructure",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/CompositeDecoder;",
        true,
        p_begin_structure
    ),
    ne!(PROTO_DECODER, "decodeSequentially", "()Z", true, p_decode_sequentially),
    ne!(
        PROTO_DECODER,
        "decodeElementIndex",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;)I",
        true,
        p_decode_element_index
    ),
    ne!(
        PROTO_DECODER,
        "decodeIntElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)I",
        true,
        p_decode_int_element
    ),
    ne!(
        PROTO_DECODER,
        "decodeLongElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)J",
        true,
        p_decode_long_element
    ),
    ne!(
        PROTO_DECODER,
        "decodeBooleanElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Z",
        true,
        p_decode_boolean_element
    ),
    ne!(
        PROTO_DECODER,
        "decodeFloatElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)F",
        true,
        p_decode_float_element
    ),
    ne!(
        PROTO_DECODER,
        "decodeDoubleElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)D",
        true,
        p_decode_double_element
    ),
    ne!(
        PROTO_DECODER,
        "decodeStringElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Ljava/lang/String;",
        true,
        p_decode_string_element
    ),
    ne!(
        PROTO_DECODER,
        "decodeBytesElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)[B",
        true,
        p_decode_bytes_element
    ),
    ne!(PROTO_DECODER, "decodeNullableSerializableElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;", true, p_decode_serializable_element),
    ne!(
        PROTO_DECODER,
        "decodeSerializableElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        p_decode_serializable_element
    ),
    ne!(
        PROTO_DECODER,
        "endStructure",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;)V",
        true,
        p_end_structure
    ),
    // ProtoBuf instance + companion entry points. The `$default`-style
    // synthetic signatures carry a trailing (int, Object) mask pair.
    ne!(
        PROTO_BUF,
        "decodeFromByteArray",
        "(Lkotlinx/serialization/DeserializationStrategy;[B)Ljava/lang/Object;",
        true,
        pb_decode_instance
    ),
    ne!(
        PROTO_BUF,
        "decodeFromByteArray$default",
        "(Lkotlinx/serialization/protobuf/ProtoBuf;Lkotlinx/serialization/DeserializationStrategy;[BILjava/lang/Object;)Ljava/lang/Object;",
        false,
        pb_decode_static
    ),
    ne!(
        "Lkotlinx/serialization/protobuf/ProtoBuf$Companion;",
        "decodeFromByteArray",
        "(Lkotlinx/serialization/DeserializationStrategy;[B)Ljava/lang/Object;",
        true,
        pb_decode_static
    ),
    ne!(
        PROTO_BUF,
        "decodeFromBufferedSource",
        "(Lkotlinx/serialization/DeserializationStrategy;Lokio/BufferedSource;)Ljava/lang/Object;",
        true,
        pb_decode_buffered_source_instance
    ),
    ne!(
        "Lkotlinx/serialization/protobuf/ProtoBuf$Companion;",
        "decodeFromBufferedSource",
        "(Lkotlinx/serialization/DeserializationStrategy;Lokio/BufferedSource;)Ljava/lang/Object;",
        true,
        pb_decode_static
    ),
    ne!(
        "Lkotlinx/serialization/protobuf/okio/ProtobufOkioKt;",
        "decodeFromBufferedSource",
        "(Lkotlinx/serialization/BinaryFormat;Lkotlinx/serialization/DeserializationStrategy;Lokio/BufferedSource;)Ljava/lang/Object;",
        false,
        pb_decode_buffered_source_static
    ),
    ne!(
        PROTO_BUF,
        "encodeToByteArray",
        "(Lkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)[B",
        true,
        pb_encode
    ),
];
