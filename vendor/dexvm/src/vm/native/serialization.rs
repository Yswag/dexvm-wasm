//! kotlinx.serialization host implementation: a small JSON parser producing
//! the `JsonElement` tree, plus the decoder / descriptor natives that the
//! extension's generated serializers (real dex bytecode, e.g. `Lg.deserialize`
//! and `Lg.serialize`) drive to decode and encode cached filter lists.
//!
//! The `JsonElement` tree is represented by [`JsonVal`]; each tree node is a
//! host object of class `JsonObject` / `JsonArray` / `JsonPrimitive` /
//! `JsonNull`. Decoding runs the *real* dex deserializers over a
//! `StreamingJsonDecoder` host object, so the result obeys the extension's
//! own serializer bytecode.

use super::*;
use crate::vm::object::JsonConfig;

fn serialization_err(vm: &mut Vm, message: impl Into<String>) -> NatErr {
    let class = "Lkotlinx/serialization/SerializationException;";
    NatErr::Throw(vm.throwable_of(class, message))
}

fn decoding_err(vm: &mut Vm, message: impl Into<String>) -> NatErr {
    let class = "Lkotlinx/serialization/json/JsonDecodingException;";
    NatErr::Throw(vm.throwable_of(class, message))
}

// ---------------------------------------------------------------------------
// JSON parsing
// ---------------------------------------------------------------------------

/// Parses a JSON document into a [`JsonVal`] tree with default (strict) Json config.
pub(crate) fn parse_json(text: &str) -> Result<JsonVal, String> {
    parse_json_with(text, false, false)
}

/// Parses a JSON document honoring kotlinx `lenient` / `allowTrailingComma`.
pub(crate) fn parse_json_with(
    text: &str,
    lenient: bool,
    allow_trailing_comma: bool,
) -> Result<JsonVal, String> {
    let mut p = Parser {
        b: text.as_bytes(),
        i: 0,
        lenient,
        allow_trailing_comma,
    };
    p.skip_ws();
    let v = p.value()?;
    p.skip_ws();
    if p.i < p.b.len() {
        return Err(format!("trailing data at byte {}", p.i));
    }
    Ok(v)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    lenient: bool,
    allow_trailing_comma: bool,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let c = self.peek();
        if c.is_some() {
            self.i += 1;
        }
        c
    }

    fn expect(&mut self, c: u8) -> Result<(), String> {
        match self.next() {
            Some(x) if x == c => Ok(()),
            other => Err(format!("expected {c:?} at byte {} got {other:?}", self.i)),
        }
    }

    fn value(&mut self) -> Result<JsonVal, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => self.string().map(JsonVal::Str),
            Some(b'\'') if self.lenient => self.string().map(JsonVal::Str),
            Some(b't') => self.literal("true").map(|_| JsonVal::Bool(true)),
            Some(b'f') => self.literal("false").map(|_| JsonVal::Bool(false)),
            Some(b'n') => self.literal("null").map(|_| JsonVal::Null),
            Some(c) if c == b'-' || c.is_ascii_digit() => self.number(),
            Some(_) if self.lenient => self.unquoted().map(JsonVal::Str),
            other => Err(format!("unexpected token {other:?} at byte {}", self.i)),
        }
    }

    fn unquoted(&mut self) -> Result<String, String> {
        let start = self.i;
        while let Some(c) = self.peek() {
            if matches!(
                c,
                b' ' | b'\t' | b'\n' | b'\r' | b',' | b']' | b'}' | b':' | b'[' | b'{'
            ) {
                break;
            }
            self.i += 1;
        }
        if self.i == start {
            return Err(format!("unexpected token at byte {}", self.i));
        }
        std::str::from_utf8(&self.b[start..self.i])
            .map(str::to_string)
            .map_err(|_| "unquoted token is not utf-8".to_string())
    }

    fn key(&mut self) -> Result<String, String> {
        self.skip_ws();
        if self.lenient {
            match self.peek() {
                Some(b'"') | Some(b'\'') => self.string(),
                Some(_) => {
                    let start = self.i;
                    while let Some(c) = self.peek() {
                        if matches!(
                            c,
                            b' ' | b'\t' | b'\n' | b'\r' | b':' | b',' | b'}' | b']'
                        ) {
                            break;
                        }
                        self.i += 1;
                    }
                    if self.i == start {
                        return Err(format!("expected key at byte {}", self.i));
                    }
                    std::str::from_utf8(&self.b[start..self.i])
                        .map(str::to_string)
                        .map_err(|_| "key is not utf-8".to_string())
                }
                None => Err("unexpected end of input in object key".into()),
            }
        } else {
            self.string()
        }
    }

    fn literal(&mut self, lit: &str) -> Result<(), String> {
        if self.b[self.i..].starts_with(lit.as_bytes()) {
            self.i += lit.len();
            Ok(())
        } else {
            Err(format!("expected literal {lit:?} at byte {}", self.i))
        }
    }

    fn object(&mut self) -> Result<JsonVal, String> {
        self.expect(b'{')?;
        let mut out = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(JsonVal::Object(out));
        }
        loop {
            self.skip_ws();
            if (self.allow_trailing_comma || self.lenient) && self.peek() == Some(b'}') {
                self.i += 1;
                break;
            }
            let k = self.key()?;
            self.skip_ws();
            self.expect(b':')?;
            let v = self.value()?;
            out.push((k, v));
            self.skip_ws();
            match self.next() {
                Some(b',') => continue,
                Some(b'}') => break,
                other => return Err(format!("expected , or }} at byte {} got {other:?}", self.i)),
            }
        }
        Ok(JsonVal::Object(out))
    }

    fn array(&mut self) -> Result<JsonVal, String> {
        self.expect(b'[')?;
        let mut out = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Ok(JsonVal::Array(out));
        }
        loop {
            self.skip_ws();
            if (self.allow_trailing_comma || self.lenient) && self.peek() == Some(b']') {
                self.i += 1;
                break;
            }
            let v = self.value()?;
            out.push(v);
            self.skip_ws();
            match self.next() {
                Some(b',') => continue,
                Some(b']') => break,
                other => return Err(format!("expected , or ] at byte {} got {other:?}", self.i)),
            }
        }
        Ok(JsonVal::Array(out))
    }

    fn string(&mut self) -> Result<String, String> {
        let quote = match self.next() {
            Some(b'"') => b'"',
            Some(b'\'') if self.lenient => b'\'',
            other => return Err(format!("expected string at byte {} got {other:?}", self.i)),
        };
        let mut out = Vec::new();
        loop {
            let Some(c) = self.next() else {
                return Err("unterminated string".into());
            };
            match c {
                c if c == quote => break,
                b'\\' => {
                    let Some(e) = self.next() else {
                        return Err("unterminated escape".into());
                    };
                    match e {
                        b'"' => out.push(b'"'),
                        b'\'' => out.push(b'\''),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0c),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let hex = self
                                .b
                                .get(self.i..self.i + 4)
                                .ok_or("truncated \\u escape")?;
                            let code = u16::from_str_radix(
                                std::str::from_utf8(hex).map_err(|_| "bad \\u escape")?,
                                16,
                            )
                            .map_err(|_| "bad \\u escape")?;
                            self.i += 4;
                            let code = if (0xD800..=0xDBFF).contains(&code)
                                && self.b.get(self.i..self.i + 2) == Some(b"\\u")
                            {
                                let lo = self
                                    .b
                                    .get(self.i + 2..self.i + 6)
                                    .and_then(|h| u16::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
                                match lo {
                                    Some(lo) if (0xDC00..=0xDFFF).contains(&lo) => {
                                        self.i += 6;
                                        0x10000 + ((u32::from(code) - 0xD800) << 10) + (u32::from(lo) - 0xDC00)
                                    }
                                    _ => u32::from(code),
                                }
                            } else {
                                u32::from(code)
                            };
                            // encode the code point as UTF-8
                            let c = char::from_u32(code).unwrap_or('\u{fffd}');
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                        }
                        other => return Err(format!("bad escape \\{other:?}")),
                    }
                }
                c if c < 0x20 => return Err(format!("control char in string at byte {}", self.i)),
                _ => out.push(c),
            }
        }
        String::from_utf8(out).map_err(|_| "string is not utf-8".to_string())
    }

    fn number(&mut self) -> Result<JsonVal, String> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.i += 1;
        }
        if self.peek() == Some(b'.') {
            self.i += 1;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.i += 1;
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            self.i += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.i += 1;
            }
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.i += 1;
            }
        }
        let text = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| "bad number")?;
        JsonVal::number(text).ok_or_else(|| format!("bad number {text:?}"))
    }
}

// ---------------------------------------------------------------------------
// element tree
// ---------------------------------------------------------------------------

// wasm: JsonNull.INSTANCE singleton (Kotlin object).
pub(crate) fn lazy_json_null_instance(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlinx/serialization/json/JsonNull;",
        Native::Json(JsonVal::Null),
    )
    .unwrap_or(JValue::Null)
}

fn json_node_class(v: &JsonVal) -> &'static str {
    match v {
        JsonVal::Object(_) => "Lkotlinx/serialization/json/JsonObject;",
        JsonVal::Array(_) => "Lkotlinx/serialization/json/JsonArray;",
        JsonVal::Null => "Lkotlinx/serialization/json/JsonNull;",
        _ => "Lkotlinx/serialization/json/JsonPrimitive;",
    }
}

fn summary_of(v: &JsonVal) -> String {
    match v {
        JsonVal::Array(items) => format!("array[{}]", items.len()),
        JsonVal::Object(m) => format!("object{{{}}}", m.len()),
        JsonVal::Str(s) => format!("str({s})"),
        JsonVal::Int(i) => format!("int({i})"),
        JsonVal::Double(d) => format!("double({d})"),
        JsonVal::Number(text) => format!("number({text})"),
        JsonVal::Bool(b) => format!("bool({b})"),
        JsonVal::Null => "null".into(),
    }
}

// wasm: exposed for coll_elems(JsonArray).
pub(crate) fn alloc_json_node(vm: &mut Vm, v: &JsonVal) -> R {
    alloc(vm, json_node_class(v), Native::Json(v.clone()))
}

fn jsonval_to_string(v: &JsonVal) -> String {
    match v {
        JsonVal::Str(s) | JsonVal::Number(s) => s.clone(),
        JsonVal::Int(i) => i.to_string(),
        JsonVal::Double(d) => crate::vm::native::fmt_f64(*d),
        JsonVal::Bool(b) => b.to_string(),
        JsonVal::Null | JsonVal::Object(_) | JsonVal::Array(_) => String::new(),
    }
}

// wasm: exposed for Keiyoushi SManga/SChapter memo round-tripping.
pub(crate) fn jsonval_to_json(v: &JsonVal) -> String {
    fn quoted(value: &str) -> String {
        let mut out = String::with_capacity(value.len() + 2);
        out.push('"');
        for c in value.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }
    match v {
        JsonVal::Object(entries) => format!(
            "{{{}}}",
            entries
                .iter()
                .map(|(key, value)| format!("{}:{}", quoted(key), jsonval_to_json(value)))
                .collect::<Vec<_>>()
                .join(",")
        ),
        JsonVal::Array(values) => format!(
            "[{}]",
            values
                .iter()
                .map(jsonval_to_json)
                .collect::<Vec<_>>()
                .join(",")
        ),
        JsonVal::Str(value) => quoted(value),
        JsonVal::Int(value) => value.to_string(),
        JsonVal::Double(value) => crate::vm::native::fmt_f64(*value),
        JsonVal::Number(text) => text.clone(),
        JsonVal::Bool(value) => value.to_string(),
        JsonVal::Null => "null".into(),
    }
}

fn json_parse_to_element(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[1])?;
    let config = json_config_of(vm, args[0]);
    let value = parse_json_with(&text, config.lenient, config.allow_trailing_comma)
        .map_err(|error| decoding_err(vm, error))?;
    alloc_json_node(vm, &value)
}

fn json_primitive_content(vm: &mut Vm, args: &[JValue]) -> R {
    let content = match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Null)) => "null".to_string(),
        Some(Native::Json(value)) => jsonval_to_string(value),
        _ => return Err(npe(vm)),
    };
    Ok(new_str(vm, &content))
}

fn json_element_get_primitive(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(
            JsonVal::Str(_)
            | JsonVal::Int(_)
            | JsonVal::Double(_)
            | JsonVal::Number(_)
            | JsonVal::Bool(_)
            | JsonVal::Null,
        )) => Ok(args[0]),
        _ => Err(iae(vm, "JsonElement is not a JsonPrimitive")),
    }
}

fn json_element_get_array(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Array(_))) => Ok(args[0]),
        _ => Err(iae(vm, "JsonElement is not a JsonArray")),
    }
}

fn json_element_get_object(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(_))) => Ok(args[0]),
        _ => Err(iae(vm, "JsonElement is not a JsonObject")),
    }
}

fn json_object_get(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let value = match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => entries
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value.clone()),
        _ => return Err(npe(vm)),
    };
    match value {
        Some(value) => alloc_json_node(vm, &value),
        None => Ok(JValue::Null),
    }
}

fn json_object_init(vm: &mut Vm, args: &[JValue]) -> R {
    let source = match payload(vm, args[1]) {
        Some(Native::Map(entries)) => entries.clone(),
        _ => return Err(npe(vm)),
    };
    let mut entries = Vec::with_capacity(source.len());
    for (key, value) in source {
        let key = jstr(vm, key)?;
        let value = match payload(vm, value) {
            Some(Native::Json(value)) => value.clone(),
            _ => return Err(iae(vm, "JsonObject map value is not a JsonElement")),
        };
        entries.push((key, value));
    }
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::Json(JsonVal::Object(entries)));
    Ok(JValue::Null)
}

fn json_object_contains_key(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let found = match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => {
            entries.iter().any(|(name, _)| name == &key)
        }
        _ => return Err(npe(vm)),
    };
    Ok(JValue::Int(i32::from(found)))
}

fn json_object_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::Json(JsonVal::Object(Vec::new())));
    Ok(JValue::Null)
}

fn json_object_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let object = match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => JsonVal::Object(entries.clone()),
        _ => return Err(npe(vm)),
    };
    alloc_json_node(vm, &object)
}

fn json_object_builder_put(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let value = match payload(vm, args[2]) {
        Some(Native::Json(value)) => value.clone(),
        _ => return Err(iae(vm, "JsonObjectBuilder value is not a JsonElement")),
    };
    let previous = match payload_mut(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => {
            if let Some((_, old)) = entries.iter_mut().find(|(name, _)| name == &key) {
                Some(std::mem::replace(old, value))
            } else {
                entries.push((key, value));
                None
            }
        }
        _ => return Err(npe(vm)),
    };
    match previous {
        Some(previous) => alloc_json_node(vm, &previous),
        None => Ok(JValue::Null),
    }
}

/// A builder's `String?` argument.
fn json_string_or_null(vm: &mut Vm, value: JValue) -> Result<JsonVal, NatErr> {
    if value.is_null_ref() {
        return Ok(JsonVal::Null);
    }
    jstr(vm, value).map(JsonVal::Str)
}

fn json_builder_put_string(vm: &mut Vm, args: &[JValue]) -> R {
    let value = json_string_or_null(vm, args[2])?;
    let element = alloc_json_node(vm, &value)?;
    json_object_builder_put(vm, &[args[0], args[1], element])?;
    Ok(element)
}

fn json_builder_put_number(vm: &mut Vm, args: &[JValue]) -> R {
    let value = if args[2].is_null_ref() {
        JsonVal::Null
    } else {
        let text = to_string_of(vm, args[2])?;
        JsonVal::number(&text).unwrap_or(JsonVal::Str(text))
    };
    let element = alloc_json_node(vm, &value)?;
    json_object_builder_put(vm, &[args[0], args[1], element])?;
    Ok(element)
}

fn json_primitive_string(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    alloc_json_node(vm, &JsonVal::Str(value))
}

fn json_primitive_is_string(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(matches!(
        payload(vm, args[0]),
        Some(Native::Json(JsonVal::Str(_)))
    ))))
}

fn json_content_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Null)) | None => Ok(JValue::Null),
        Some(Native::Json(value)) => {
            let content = jsonval_to_string(value);
            Ok(new_str(vm, &content))
        }
        _ => Err(npe(vm)),
    }
}

fn json_array_init(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[1])?
        .into_iter()
        .map(|value| match payload(vm, value) {
            Some(Native::Json(value)) => Ok(value.clone()),
            _ => Err(npe(vm)),
        })
        .collect::<Result<Vec<_>, _>>()?;
    // wasm: new-instance leaves native=None until <init> installs Native::Json.
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::Json(JsonVal::Array(values)));
    Ok(JValue::Null)
}

fn json_array_get(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    let value = match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Array(values))) if index >= 0 => {
            values.get(index as usize).cloned()
        }
        _ => None,
    }
    .ok_or_else(|| ioobe(vm, index))?;
    alloc_json_node(vm, &value)
}

fn json_array_size(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Array(values))) => Ok(JValue::Int(values.len() as i32)),
        _ => Err(npe(vm)),
    }
}

fn json_array_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    let values = match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Array(values))) => values.clone(),
        _ => return Err(npe(vm)),
    };
    let mut nodes = Vec::with_capacity(values.len());
    for value in values {
        nodes.push(alloc_json_node(vm, &value)?);
    }
    let list = list_alloc(vm, nodes)?;
    list_iterator(vm, &[list])
}

fn json_object_values(vm: &mut Vm, args: &[JValue]) -> R {
    let values = match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => entries
            .iter()
            .map(|(_, value)| value.clone())
            .collect::<Vec<_>>(),
        _ => return Err(npe(vm)),
    };
    let mut nodes = Vec::with_capacity(values.len());
    for value in values {
        nodes.push(alloc_json_node(vm, &value)?);
    }
    list_alloc(vm, nodes)
}

fn descriptor_push_annotation(vm: &mut Vm, args: &[JValue]) -> R {
    // Capture the annotation object (e.g. @ProtoNumber(n)) on the most
    // recently added element — the protobuf decoder reads these to map wire
    // field numbers back to descriptor indexes.
    let anno = args.get(1).copied().unwrap_or(JValue::Null);
    if let Some(Native::SerialDescriptor {
        element_annotations,
        ..
    }) = payload_mut(vm, args[0])
    {
        if let Some(last) = element_annotations.last_mut() {
            last.push(anno);
        }
    }
    Ok(JValue::Null)
}

/// `PluginGeneratedSerialDescriptor.pushClassAnnotation(annotation)` — class
/// annotations are not tracked separately yet; avoid appending them to the
/// last element's annotation list.
fn descriptor_push_class_annotation(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

// wasm: kotlinx.serialization.descriptors.SerialKind singletons & getKind().
pub(crate) fn lazy_serial_kind_enum(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/serialization/descriptors/SerialKind$ENUM;", Native::Opaque)
        .unwrap_or(JValue::Null)
}
pub(crate) fn lazy_serial_kind_contextual(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/serialization/descriptors/SerialKind$CONTEXTUAL;", Native::Opaque)
        .unwrap_or(JValue::Null)
}
pub(crate) fn lazy_structure_kind_class(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/serialization/descriptors/StructureKind$CLASS;", Native::Opaque)
        .unwrap_or(JValue::Null)
}
pub(crate) fn lazy_structure_kind_list(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/serialization/descriptors/StructureKind$LIST;", Native::Opaque)
        .unwrap_or(JValue::Null)
}
pub(crate) fn lazy_structure_kind_map(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/serialization/descriptors/StructureKind$MAP;", Native::Opaque)
        .unwrap_or(JValue::Null)
}
pub(crate) fn lazy_structure_kind_object(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/serialization/descriptors/StructureKind$OBJECT;", Native::Opaque)
        .unwrap_or(JValue::Null)
}
pub(crate) fn lazy_primitive_kind_string(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/serialization/descriptors/PrimitiveKind$STRING;", Native::Opaque).unwrap_or(JValue::Null)
}
pub(crate) fn lazy_primitive_kind_int(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/serialization/descriptors/PrimitiveKind$INT;", Native::Opaque).unwrap_or(JValue::Null)
}
pub(crate) fn lazy_primitive_kind_long(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/serialization/descriptors/PrimitiveKind$LONG;", Native::Opaque).unwrap_or(JValue::Null)
}
pub(crate) fn lazy_primitive_kind_boolean(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/serialization/descriptors/PrimitiveKind$BOOLEAN;", Native::Opaque).unwrap_or(JValue::Null)
}
pub(crate) fn lazy_primitive_kind_float(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/serialization/descriptors/PrimitiveKind$FLOAT;", Native::Opaque).unwrap_or(JValue::Null)
}
pub(crate) fn lazy_primitive_kind_double(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/serialization/descriptors/PrimitiveKind$DOUBLE;", Native::Opaque).unwrap_or(JValue::Null)
}
pub(crate) fn lazy_primitive_kind_byte(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/serialization/descriptors/PrimitiveKind$BYTE;", Native::Opaque).unwrap_or(JValue::Null)
}
pub(crate) fn lazy_primitive_kind_short(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/serialization/descriptors/PrimitiveKind$SHORT;", Native::Opaque).unwrap_or(JValue::Null)
}
pub(crate) fn lazy_primitive_kind_char(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/serialization/descriptors/PrimitiveKind$CHAR;", Native::Opaque).unwrap_or(JValue::Null)
}
// wasm: kotlinx.serialization.protobuf.ProtoIntegerType enum constants.
pub(crate) fn lazy_proto_int_default(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlinx/serialization/protobuf/ProtoIntegerType;",
        Native::Enum { name: "DEFAULT".into(), ordinal: 0 },
    )
    .unwrap_or(JValue::Null)
}
pub(crate) fn lazy_proto_int_signed(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlinx/serialization/protobuf/ProtoIntegerType;",
        Native::Enum { name: "SIGNED".into(), ordinal: 1 },
    )
    .unwrap_or(JValue::Null)
}
pub(crate) fn lazy_proto_int_fixed(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlinx/serialization/protobuf/ProtoIntegerType;",
        Native::Enum { name: "FIXED".into(), ordinal: 2 },
    )
    .unwrap_or(JValue::Null)
}
fn proto_type_type(vm: &mut Vm, _args: &[JValue]) -> R {
    let fr = crate::vm::FieldRef {
        class_desc: vm.intern("Lkotlinx/serialization/protobuf/ProtoIntegerType;"),
        name: vm.intern("DEFAULT"),
        ty: vm.intern("Lkotlinx/serialization/protobuf/ProtoIntegerType;"),
    };
    vm.static_field_get(fr).map_err(nat_fatal)
}
fn proto_int_values(vm: &mut Vm, _args: &[JValue]) -> R {
    let mut items = Vec::with_capacity(3);
    for name in ["DEFAULT", "SIGNED", "FIXED"] {
        let fr = crate::vm::FieldRef {
            class_desc: vm.intern("Lkotlinx/serialization/protobuf/ProtoIntegerType;"),
            name: vm.intern(name),
            ty: vm.intern("Lkotlinx/serialization/protobuf/ProtoIntegerType;"),
        };
        items.push(vm.static_field_get(fr).map_err(nat_fatal)?);
    }
    alloc(
        vm,
        "[Lkotlinx/serialization/protobuf/ProtoIntegerType;",
        Native::Array(ArrayData::Obj(items)),
    )
}
/// Follows a [`Native::NullableSerialDescriptor`] wrapper to the underlying
/// descriptor payload (if it is host-backed).
fn descriptor_payload<'a>(vm: &'a Vm, desc: JValue) -> Option<&'a Native> {
    match payload(vm, desc)? {
        Native::NullableSerialDescriptor { inner } => descriptor_payload(vm, *inner),
        other => Some(other),
    }
}

fn descriptor_kind_desc(vm: &Vm, desc: JValue) -> &'static str {
    match descriptor_payload(vm, desc) {
        Some(Native::SerialDescriptor { kind_desc, .. }) => *kind_desc,
        _ => "Lkotlinx/serialization/descriptors/StructureKind$CLASS;",
    }
}

fn descriptor_owner(vm: &Vm, desc: JValue) -> JValue {
    match descriptor_payload(vm, desc) {
        Some(Native::SerialDescriptor { owner, .. }) => *owner,
        _ => JValue::Null,
    }
}

fn descriptor_elements(vm: &Vm, desc: JValue) -> Vec<String> {
    match descriptor_payload(vm, desc) {
        Some(Native::SerialDescriptor { elements, .. }) => elements.clone(),
        _ => Vec::new(),
    }
}

fn descriptor_optional(vm: &Vm, desc: JValue) -> Vec<bool> {
    match descriptor_payload(vm, desc) {
        Some(Native::SerialDescriptor { optional, .. }) => optional.clone(),
        _ => Vec::new(),
    }
}

fn descriptor_name(vm: &Vm, desc: JValue) -> String {
    match descriptor_payload(vm, desc) {
        Some(Native::SerialDescriptor { name, .. }) => name.clone(),
        _ => String::new(),
    }
}

fn descriptor_element_annotations_at(vm: &Vm, desc: JValue, index: usize) -> Vec<JValue> {
    match descriptor_payload(vm, desc) {
        Some(Native::SerialDescriptor {
            element_annotations,
            ..
        }) => element_annotations
            .get(index)
            .cloned()
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn nullable_descriptor(vm: &mut Vm, inner: JValue) -> R {
    if matches!(payload(vm, inner), Some(Native::NullableSerialDescriptor { .. })) {
        return Ok(inner);
    }
    alloc(
        vm,
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        Native::NullableSerialDescriptor { inner },
    )
}

/// Gets the descriptor of a serializer, handling host serializer markers
/// directly instead of trying to invoke guest `getDescriptor()` on them.
fn serializer_get_descriptor(vm: &mut Vm, serializer: JValue) -> R {
    enum Kind {
        Nullable(JValue),
        Primitive,
        Enum,
        List,
        Map,
        JsonElement,
        Guest,
        Missing,
    }
    let kind = match payload(vm, serializer) {
        Some(Native::NullableSerializer { inner }) => Kind::Nullable(*inner),
        Some(Native::PrimitiveSerializer(_)) => Kind::Primitive,
        Some(Native::EnumSerializer { .. }) => Kind::Enum,
        Some(Native::ArrayListSerializer { .. }) => Kind::List,
        Some(Native::LinkedHashMapSerializer { .. }) => Kind::Map,
        Some(Native::JsonElementSerializer) => Kind::JsonElement,
        Some(_) => Kind::Guest,
        None if matches!(serializer, JValue::Obj(_)) => Kind::Guest,
        None => Kind::Missing,
    };
    match kind {
        Kind::Nullable(inner) => {
            let inner_desc = serializer_get_descriptor(vm, inner)?;
            nullable_descriptor(vm, inner_desc)
        }
        Kind::Primitive => primitive_serializer_descriptor(vm, &[serializer]),
        Kind::Enum => enum_serializer_descriptor(vm, &[serializer]),
        Kind::List => array_list_serializer_descriptor(vm, &[serializer]),
        Kind::Map => linked_hash_map_descriptor(vm, &[serializer]),
        Kind::JsonElement => alloc(
            vm,
            "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
            Native::SerialDescriptor {
                name: "kotlinx.serialization.json.JsonElement".into(),
                elements: Vec::new(),
                element_annotations: Vec::new(),
                optional: Vec::new(),
                kind_desc: "Lkotlinx/serialization/descriptors/StructureKind$CLASS;",
                owner: serializer,
            },
        ),
        Kind::Missing => Err(npe(vm)),
        Kind::Guest => {
            let JValue::Obj(o) = serializer else {
                return Err(npe(vm));
            };
            let mref = MethodRef {
                name: vm.intern("getDescriptor"),
                sig: vm.intern("()Lkotlinx/serialization/descriptors/SerialDescriptor;"),
                ret: 0,
                args: Vec::new(),
                class_desc: 0,
            };
            let target = vm
                .resolve_target(InvokeKind::Interface, &mref, Some(o), 0)
                .map_err(nat_fatal)?;
            vm.call_target(target, vec![serializer]).map_err(nat_fatal)
        }
    }
}

fn descriptor_get_kind(vm: &mut Vm, args: &[JValue]) -> R {
    let kind_desc = descriptor_kind_desc(vm, args[0]);
    let fr = crate::vm::FieldRef {
        class_desc: vm.intern(kind_desc),
        name: vm.intern("INSTANCE"),
        ty: vm.intern(kind_desc),
    };
    vm.static_field_get(fr).map_err(nat_fatal)
}
fn enum_descriptor_get_kind(vm: &mut Vm, _args: &[JValue]) -> R {
    let fr = crate::vm::FieldRef {
        class_desc: vm.intern("Lkotlinx/serialization/descriptors/SerialKind$ENUM;"),
        name: vm.intern("INSTANCE"),
        ty: vm.intern("Lkotlinx/serialization/descriptors/SerialKind$ENUM;"),
    };
    vm.static_field_get(fr).map_err(nat_fatal)
}
// wasm: SerialDescriptor.getElementDescriptor(index); handles host markers
// (PrimitiveSerializer / EnumSerializer / NullableSerializer) without calling
// guest childSerializers() on them.
fn descriptor_get_element_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    let idx = int_of(vm, args[1]);
    let owner = descriptor_owner(vm, args[0]);
    enum Source {
        Serializer(JValue),
        Primitive,
        Enum,
        Nullable(JValue),
        Guest,
        Missing,
    }
    let source = match payload(vm, owner) {
        Some(Native::ArrayListSerializer { child }) => Source::Serializer(*child),
        Some(Native::LinkedHashMapSerializer { key, value }) => {
            Source::Serializer(if idx == 0 { *key } else { *value })
        }
        Some(Native::TupleSerializer(children)) => children
            .get(idx.max(0) as usize)
            .copied()
            .map(Source::Serializer)
            .unwrap_or(Source::Missing),
        Some(Native::PrimitiveSerializer(_)) => Source::Primitive,
        Some(Native::EnumSerializer { .. }) => Source::Enum,
        Some(Native::NullableSerializer { inner }) => Source::Nullable(*inner),
        Some(Native::JsonElementSerializer) => Source::Serializer(owner),
        _ => {
            if matches!(owner, JValue::Obj(_)) {
                Source::Guest
            } else {
                Source::Missing
            }
        }
    };
    match source {
        Source::Serializer(child) => serializer_get_descriptor(vm, child),
        Source::Primitive => primitive_serializer_descriptor(vm, &[owner]),
        Source::Enum => enum_serializer_descriptor(vm, &[owner]),
        Source::Nullable(inner) => {
            let inner_desc = serializer_get_descriptor(vm, inner)?;
            descriptor_get_element_descriptor(vm, &[inner_desc, JValue::Int(idx)])
        }
        Source::Missing => Err(ioobe(vm, idx)),
        Source::Guest => {
            let JValue::Obj(o) = owner else {
                return Err(ioobe(vm, idx));
            };
            let mref = MethodRef {
                name: vm.intern("childSerializers"),
                sig: vm.intern("()[Lkotlinx/serialization/KSerializer;"),
                ret: 0,
                args: Vec::new(),
                class_desc: 0,
            };
            let target = vm
                .resolve_target(InvokeKind::Interface, &mref, Some(o), 0)
                .map_err(nat_fatal)?;
            let arr = vm.call_target(target, vec![owner]).map_err(nat_fatal)?;
            let child_ser = match payload(vm, arr) {
                Some(Native::Array(ArrayData::Obj(items))) if idx >= 0 => items
                    .get(idx as usize)
                    .copied()
                    .unwrap_or(JValue::Null),
                _ => JValue::Null,
            };
            if child_ser.is_null_ref() {
                return Err(ioobe(vm, idx));
            }
            serializer_get_descriptor(vm, child_ser)
        }
    }
}
fn primitive_serializer_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::PrimitiveSerializer(kind)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    let (name, kind_desc) = match kind {
        PrimitiveSerializerKind::String => (
            "kotlin.String",
            "Lkotlinx/serialization/descriptors/PrimitiveKind$STRING;",
        ),
        PrimitiveSerializerKind::Int => {
            let cls = match args[0] {
                JValue::Obj(id) => vm.str_of(vm.classes[vm.arena.objects[id as usize].class as usize].descriptor),
                _ => "",
            };
            if cls.contains("BooleanSerializer") {
                ("kotlin.Boolean", "Lkotlinx/serialization/descriptors/PrimitiveKind$BOOLEAN;")
            } else {
                ("kotlin.Int", "Lkotlinx/serialization/descriptors/PrimitiveKind$INT;")
            }
        }
        PrimitiveSerializerKind::Long => (
            "kotlin.Long",
            "Lkotlinx/serialization/descriptors/PrimitiveKind$LONG;",
        ),
        PrimitiveSerializerKind::Float => (
            "kotlin.Float",
            "Lkotlinx/serialization/descriptors/PrimitiveKind$FLOAT;",
        ),
        PrimitiveSerializerKind::Double => (
            "kotlin.Double",
            "Lkotlinx/serialization/descriptors/PrimitiveKind$DOUBLE;",
        ),
        PrimitiveSerializerKind::Instant => (
            "kotlin.time.Instant",
            "Lkotlinx/serialization/descriptors/PrimitiveKind$STRING;",
        ),
    };
    alloc(
        vm,
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        Native::SerialDescriptor {
            name: name.into(),
            elements: Vec::new(),
            element_annotations: Vec::new(),
            optional: Vec::new(),
            kind_desc,
            owner: args[0],
        },
    )
}
// wasm: additional SerialDescriptor query methods used by ProtoBuf/custom decoders.
fn descriptor_get_element_annotations(vm: &mut Vm, args: &[JValue]) -> R {
    let idx = int_of(vm, args[1]);
    let items = if idx >= 0 {
        descriptor_element_annotations_at(vm, args[0], idx as usize)
    } else {
        Vec::new()
    };
    list_alloc(vm, items)
}
fn descriptor_get_annotations(vm: &mut Vm, _args: &[JValue]) -> R {
    list_alloc(vm, Vec::new())
}
fn descriptor_get_element_index(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    let idx = descriptor_elements(vm, args[0])
        .iter()
        .position(|e| e == &name)
        .map(|i| i as i32)
        .unwrap_or(-3);
    Ok(JValue::Int(idx))
}
fn json_payload(vm: &Vm, v: JValue) -> Option<JsonVal> {
    match payload(vm, v) {
        Some(Native::Json(value)) => Some(value.clone()),
        _ => None,
    }
}

fn json_node_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(value) = json_payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(new_str(vm, &jsonval_to_json(&value)))
}

fn json_equal(a: &JsonVal, b: &JsonVal) -> bool {
    match (a, b) {
        (JsonVal::Object(a), JsonVal::Object(b)) => {
            a.len() == b.len()
                && a.iter().all(|(key, value)| {
                    b.iter()
                        .find(|(other, _)| other == key)
                        .is_some_and(|(_, other)| json_equal(value, other))
                })
        }
        (JsonVal::Array(a), JsonVal::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| json_equal(a, b))
        }
        (a, b) => a == b,
    }
}

fn json_hash(value: &JsonVal) -> i32 {
    let text_hash = |text: &str| {
        text.encode_utf16().fold(0i32, |hash, unit| {
            hash.wrapping_mul(31).wrapping_add(i32::from(unit))
        })
    };
    match value {
        JsonVal::Object(entries) => entries.iter().fold(0i32, |hash, (key, value)| {
            hash.wrapping_add(text_hash(key) ^ json_hash(value))
        }),
        JsonVal::Array(items) => items.iter().fold(1i32, |hash, item| {
            hash.wrapping_mul(31).wrapping_add(json_hash(item))
        }),
        other => text_hash(&jsonval_to_json(other)),
    }
}

fn json_node_equals(vm: &mut Vm, args: &[JValue]) -> R {
    let equal = match (json_payload(vm, args[0]), json_payload(vm, args[1])) {
        (Some(a), Some(b)) => json_equal(&a, &b),
        _ => false,
    };
    Ok(JValue::Int(i32::from(equal)))
}

fn json_node_hash_code(vm: &mut Vm, args: &[JValue]) -> R {
    let hash = json_payload(vm, args[0]).map_or(0, |value| json_hash(&value));
    Ok(JValue::Int(hash))
}

fn descriptor_is_element_optional(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    let optional = descriptor_optional(vm, args[0])
        .get(index.max(0) as usize)
        .copied()
        .unwrap_or(false);
    Ok(JValue::Int(i32::from(optional)))
}

fn descriptor_is_nullable(vm: &mut Vm, args: &[JValue]) -> R {
    let nullable = matches!(
        payload(vm, args[0]),
        Some(Native::NullableSerialDescriptor { .. })
    );
    Ok(JValue::Int(i32::from(nullable)))
}

fn descriptor_false(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(0))
}

fn object_members(vm: &Vm, element: JValue) -> Vec<(String, JsonVal)> {
    match payload(vm, element) {
        Some(Native::Json(JsonVal::Object(m))) => m.clone(),
        _ => Vec::new(),
    }
}

fn member_by_index(
    vm: &mut Vm,
    element: JValue,
    descriptor: JValue,
    index: i32,
) -> Option<JsonVal> {
    let find = |vm: &Vm, name: &str| match payload(vm, element) {
        Some(Native::Json(JsonVal::Object(members))) => members
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone()),
        _ => None,
    };
    let name = descriptor_elements(vm, descriptor).get(index as usize)?.clone();
    find(vm, &name).or_else(|| {
        json_alternative_names(vm, descriptor, index as usize)
            .iter()
            .find_map(|name| find(vm, name))
    })
}

/// wasm: `@JsonNames` alternatives of a descriptor element.
fn json_alternative_names(vm: &mut Vm, descriptor: JValue, index: usize) -> Vec<String> {
    let annotations = descriptor_element_annotations_at(vm, descriptor, index);
    let Ok(json_names) = vm.ensure_class_by_desc("Lkotlinx/serialization/json/JsonNames;") else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for annotation in annotations {
        let JValue::Obj(id) = annotation else {
            continue;
        };
        let class = obj_class(vm, id);
        if !vm.is_assignable(class, json_names).unwrap_or(false) {
            continue;
        }
        let Ok(array) = vm.invoke_virtual(annotation, "names", "()[Ljava/lang/String;") else {
            continue;
        };
        if let Some(Native::Array(ArrayData::Obj(items))) = payload(vm, array) {
            for item in items.clone() {
                names.extend(jstr(vm, item));
            }
        }
    }
    names
}

// ---------------------------------------------------------------------------
// serializer dispatch
// ---------------------------------------------------------------------------

/// Invokes `deserializer.deserialize(decoder)` (interface dispatch into real
/// dex bytecode where the serializer is a dex class).
pub(crate) fn invoke_deserialize(vm: &mut Vm, serializer: JValue, decoder: JValue) -> R {
    if crate::vm::trace_enabled() {
        eprintln!("DEXVM_TRACE native invoke_deserialize");
    }
    let JValue::Obj(o) = serializer else {
        return Err(nat_fatal(JvmError::Resolution(
            "deserialize: null serializer".into(),
        )));
    };
    let mref = MethodRef {
        name: vm.intern("deserialize"),
        sig: vm.intern("(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;"),
        ret: 0,
        args: Vec::new(),
        class_desc: 0,
    };
    let target = vm
        .resolve_target(InvokeKind::Interface, &mref, Some(o), 0)
        .map_err(nat_fatal)?;
    vm.call_target(target, vec![serializer, decoder])
        .map_err(nat_fatal)
}

/// Invokes the extension's generated `serializer.serialize(encoder, value)`.
fn invoke_serialize(
    vm: &mut Vm,
    serializer: JValue,
    encoder: JValue,
    value: JValue,
) -> Result<(), NatErr> {
    let JValue::Obj(o) = serializer else {
        return Err(nat_fatal(JvmError::Resolution(
            "serialize: null serializer".into(),
        )));
    };
    let mref = MethodRef {
        name: vm.intern("serialize"),
        sig: vm.intern("(Lkotlinx/serialization/encoding/Encoder;Ljava/lang/Object;)V"),
        ret: 0,
        args: Vec::new(),
        class_desc: 0,
    };
    let target = vm
        .resolve_target(InvokeKind::Interface, &mref, Some(o), 0)
        .map_err(nat_fatal)?;
    vm.call_target(target, vec![serializer, encoder, value])
        .map_err(nat_fatal)?;
    Ok(())
}

fn json_decoder(
    vm: &mut Vm,
    element: JValue,
    module: Option<JValue>,
    config: JsonConfig,
) -> R {
    alloc(
        vm,
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        Native::JsonDecoder {
            element,
            members: None,
            index: 0,
            module,
            config,
        },
    )
}

/// SerializersModule attached to a Json object, if any.
fn json_module_of(vm: &Vm, json: JValue) -> Option<JValue> {
    match payload(vm, json) {
        Some(Native::JsonWithModule { module, .. }) => *module,
        _ => None,
    }
}

/// Json configuration attached to a Json object (defaults when absent).
fn json_config_of(vm: &Vm, json: JValue) -> JsonConfig {
    match payload(vm, json) {
        Some(Native::JsonWithModule { config, .. }) => *config,
        _ => JsonConfig::app(),
    }
}

fn json_number_to_i32(v: &JsonVal, allow_str: bool) -> Option<i32> {
    let v = &*v.plain_number();
    match v {
        JsonVal::Int(i) => i32::try_from(*i).ok(),
        JsonVal::Double(d)
            if d.is_finite()
                && d.fract() == 0.0
                && *d >= f64::from(i32::MIN)
                && *d <= f64::from(i32::MAX) =>
        {
            Some(*d as i32)
        }
        JsonVal::Str(s) if allow_str => s.trim().parse::<i32>().ok(),
        _ => None,
    }
}

fn json_number_to_i64(v: &JsonVal, allow_str: bool) -> Option<i64> {
    let v = &*v.plain_number();
    match v {
        JsonVal::Int(i) => Some(*i),
        JsonVal::Double(d)
            if d.is_finite()
                && d.fract() == 0.0
                && *d >= -9223372036854775808.0
                && *d < 9223372036854775808.0 =>
        {
            Some(*d as i64)
        }
        JsonVal::Str(s) if allow_str => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn json_number_to_f32(v: &JsonVal, allow_str: bool) -> Option<f32> {
    let v = &*v.plain_number();
    match v {
        JsonVal::Int(i) => Some(*i as f32),
        JsonVal::Double(d) => Some(*d as f32),
        JsonVal::Str(s) if allow_str => s.trim().parse::<f32>().ok(),
        _ => None,
    }
}

fn json_number_to_f64(v: &JsonVal, allow_str: bool) -> Option<f64> {
    let v = &*v.plain_number();
    match v {
        JsonVal::Int(i) => Some(*i as f64),
        JsonVal::Double(d) => Some(*d),
        JsonVal::Str(s) if allow_str => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn json_bool_value(v: &JsonVal, allow_str: bool) -> Option<bool> {
    match v {
        JsonVal::Bool(b) => Some(*b),
        JsonVal::Str(s) if allow_str => {
            let t = s.trim();
            if t.eq_ignore_ascii_case("true") {
                Some(true)
            } else if t.eq_ignore_ascii_case("false") {
                Some(false)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Decodes and boxes a primitive serializer result, rejecting null/object/array
/// and mismatched scalar kinds with SerializationException.
fn primitive_decode_boxed(
    vm: &mut Vm,
    serializer: JValue,
    kind: PrimitiveSerializerKind,
    value: &JsonVal,
    lenient: bool,
) -> R {
    // wasm: PrimitiveSerializer returns Object; box primitives (Boolean as java.lang.Boolean).
    let is_bool = match serializer {
        JValue::Obj(id) => vm
            .str_of(vm.classes[vm.arena.objects[id as usize].class as usize].descriptor)
            .contains("BooleanSerializer"),
        _ => false,
    };
    match kind {
        PrimitiveSerializerKind::String => match value {
            JsonVal::Str(s) => Ok(new_str(vm, s)),
            JsonVal::Int(_) | JsonVal::Double(_) | JsonVal::Number(_) | JsonVal::Bool(_)
                if lenient =>
            {
                Ok(new_str(vm, &jsonval_to_string(value)))
            }
            other => Err(decoding_err(
                vm,
                format!("Expected string literal but got {}", summary_of(other)),
            )),
        },
        PrimitiveSerializerKind::Int if is_bool => match json_bool_value(value, true) {
            Some(b) => alloc(vm, "Ljava/lang/Boolean;", Native::BoolBox(b)),
            None => Err(decoding_err(
                vm,
                format!("Expected boolean literal but got {}", summary_of(value)),
            )),
        },
        PrimitiveSerializerKind::Int => match json_number_to_i32(value, true) {
            Some(n) => alloc(vm, "Ljava/lang/Integer;", Native::IntBox(n)),
            None => Err(decoding_err(
                vm,
                format!("Expected int literal but got {}", summary_of(value)),
            )),
        },
        PrimitiveSerializerKind::Long => match json_number_to_i64(value, true) {
            Some(n) => alloc(vm, "Ljava/lang/Long;", Native::LongBox(n)),
            None => Err(decoding_err(
                vm,
                format!("Expected long literal but got {}", summary_of(value)),
            )),
        },
        PrimitiveSerializerKind::Float => match json_number_to_f32(value, true) {
            Some(n) => alloc(vm, "Ljava/lang/Float;", Native::FloatBox(n)),
            None => Err(decoding_err(
                vm,
                format!("Expected float literal but got {}", summary_of(value)),
            )),
        },
        PrimitiveSerializerKind::Double => match json_number_to_f64(value, true) {
            Some(n) => alloc(vm, "Ljava/lang/Double;", Native::DoubleBox(n)),
            None => Err(decoding_err(
                vm,
                format!("Expected double literal but got {}", summary_of(value)),
            )),
        },
        PrimitiveSerializerKind::Instant => match value {
            JsonVal::Str(text) => decode_instant(vm, text),
            other => Err(decoding_err(
                vm,
                format!("Expected string literal but got {}", summary_of(other)),
            )),
        },
    }
}

pub(crate) fn decode_instant(vm: &mut Vm, text: &str) -> R {
    match crate::vm::native::parse_iso_instant(text) {
        Some(millis) => alloc(vm, "Lkotlin/time/Instant;", Native::EpochMillis(millis)),
        None => Err(iae(vm, format!("Failed to parse an instant from '{text}'"))),
    }
}

/// Runs a serializer over an element tree: `JsonElementSerializer` returns
/// the element itself; `ArrayListSerializer` decodes each array item through
/// its child serializer.
fn run_serializer(
    vm: &mut Vm,
    serializer: JValue,
    element: JValue,
    module: Option<JValue>,
    config: JsonConfig,
) -> R {
    enum HostKind {
        Nullable(JValue),
        Element,
        Primitive(PrimitiveSerializerKind),
        List(JValue),
        Map(JValue, JValue),
        Guest,
        Unsupported,
    }
    let kind = match payload(vm, serializer) {
        Some(Native::NullableSerializer { inner }) => HostKind::Nullable(*inner),
        Some(Native::JsonElementSerializer) => HostKind::Element,
        Some(Native::PrimitiveSerializer(kind)) => HostKind::Primitive(*kind),
        Some(Native::ArrayListSerializer { child }) => HostKind::List(*child),
        Some(Native::LinkedHashMapSerializer { key, value }) => HostKind::Map(*key, *value),
        Some(_) => HostKind::Guest,
        None if matches!(serializer, JValue::Obj(_)) => HostKind::Guest,
        None => HostKind::Unsupported,
    };
    match kind {
        HostKind::Nullable(inner) => {
            if matches!(payload(vm, element), Some(Native::Json(JsonVal::Null))) {
                return Ok(JValue::Null);
            }
            run_serializer(vm, inner, element, module, config)
        }
        HostKind::Element => Ok(element),
        HostKind::Primitive(kind) => {
            let value = match payload(vm, element) {
                Some(Native::Json(value)) => value.clone(),
                _ => JsonVal::Null,
            };
            primitive_decode_boxed(vm, serializer, kind, &value, config.lenient)
        }
        HostKind::List(child) => {
            let items = match payload(vm, element) {
                Some(Native::Json(JsonVal::Array(items))) => items.clone(),
                _ => {
                    return Err(decoding_err(vm, "Expected JSON array for list serializer"));
                }
            };
            if crate::vm::trace_enabled() {
                eprintln!(
                    "DEXVM_TRACE run_serializer array-branch items={}",
                    items.len()
                );
            }
            let mut out = Vec::with_capacity(items.len());
            for item in &items {
                let node = alloc_json_node(vm, item)?;
                out.push(run_serializer(vm, child, node, module, config)?);
            }
            alloc(vm, "Ljava/util/ArrayList;", Native::List(out))
        }
        HostKind::Map(key, value_ser) => {
            decode_map(vm, key, value_ser, element, module, config)
        }
        HostKind::Guest => {
            if matches!(payload(vm, element), Some(Native::Json(JsonVal::Null))) {
                return Err(decoding_err(
                    vm,
                    "Unexpected JSON null for non-nullable value",
                ));
            }
            let dec = json_decoder(vm, element, module, config)?;
            invoke_deserialize(vm, serializer, dec)
        }
        HostKind::Unsupported => {
            let desc = match serializer {
                JValue::Obj(o) => vm
                    .class_desc_str(vm.arena.objects[o as usize].class)
                    .to_string(),
                _ => String::new(),
            };
            Err(nat_fatal(JvmError::Resolution(format!(
                "decode: unsupported serializer class {desc}"
            ))))
        }
    }
}

fn json_encoder(vm: &mut Vm, config: JsonConfig) -> R {
    alloc(
        vm,
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        Native::JsonEncoderWithConfig {
            value: None,
            elements: Vec::new(),
            config,
        },
    )
}

/// Encodes a value using either a host serializer marker or the extension's
/// generated serializer bytecode.
fn run_serializer_encode(
    vm: &mut Vm,
    serializer: JValue,
    value: JValue,
    config: JsonConfig,
) -> Result<JsonVal, NatErr> {
    enum EncodeKind {
        Nullable(JValue),
        Element,
        Primitive(PrimitiveSerializerKind),
        List(JValue),
        RefArray(JValue),
        Tuple(Vec<JValue>),
        Map(JValue, JValue),
        Guest,
    }
    let kind = match payload(vm, serializer) {
        Some(Native::NullableSerializer { inner }) => EncodeKind::Nullable(*inner),
        Some(Native::JsonElementSerializer) => EncodeKind::Element,
        Some(Native::PrimitiveSerializer(kind)) => EncodeKind::Primitive(*kind),
        Some(Native::ArrayListSerializer { child }) => EncodeKind::List(*child),
        Some(Native::ReferenceArraySerializer { child, .. }) => EncodeKind::RefArray(*child),
        Some(Native::TupleSerializer(children)) => EncodeKind::Tuple(children.clone()),
        Some(Native::LinkedHashMapSerializer { key, value }) => EncodeKind::Map(*key, *value),
        _ => EncodeKind::Guest,
    };
    match kind {
        EncodeKind::Nullable(inner) => {
            if value.is_null_ref() {
                return Ok(JsonVal::Null);
            }
            return run_serializer_encode(vm, inner, value, config);
        }
        EncodeKind::Element => {
            return match payload(vm, value) {
                Some(Native::Json(value)) => Ok(value.clone()),
                _ => Err(iae(vm, "JsonElement serializer expects JsonElement")),
            };
        }
        EncodeKind::Primitive(kind) => {
            // wasm: BooleanSerializer shares PrimitiveSerializerKind::Int; preserve JSON boolean.
            let is_bool = match serializer {
                JValue::Obj(id) => vm
                    .str_of(vm.classes[vm.arena.objects[id as usize].class as usize].descriptor)
                    .contains("BooleanSerializer"),
                _ => false,
            };
            return Ok(match kind {
                PrimitiveSerializerKind::String => JsonVal::Str(jstr(vm, value)?),
                PrimitiveSerializerKind::Int if is_bool => JsonVal::Bool(int_of(vm, value) != 0),
                PrimitiveSerializerKind::Int => JsonVal::Int(i64::from(int_of(vm, value))),
                PrimitiveSerializerKind::Long => JsonVal::Int(long_of(vm, value)),
                PrimitiveSerializerKind::Float => json_float(float_of(vm, value)),
                PrimitiveSerializerKind::Double => JsonVal::Double(double_of(vm, value)),
                PrimitiveSerializerKind::Instant => JsonVal::Str(to_string_of(vm, value)?),
            });
        }
        EncodeKind::List(child) => {
            let values = coll_elems(vm, value)?;
            let mut encoded = Vec::with_capacity(values.len());
            for value in values {
                encoded.push(run_serializer_encode(vm, child, value, config)?);
            }
            return Ok(JsonVal::Array(encoded));
        }
        EncodeKind::RefArray(child) => {
            let values = match payload(vm, value) {
                Some(Native::Array(ArrayData::Obj(items))) => items.clone(),
                _ => return Err(npe(vm)),
            };
            let mut encoded = Vec::with_capacity(values.len());
            for value in values {
                encoded.push(run_serializer_encode(vm, child, value, config)?);
            }
            return Ok(JsonVal::Array(encoded));
        }
        EncodeKind::Tuple(children) => {
            let values = match payload(vm, value) {
                Some(Native::Pair(a, b)) => vec![*a, *b],
                Some(Native::Triple(a, b, c)) => vec![*a, *b, *c],
                _ => return Err(npe(vm)),
            };
            let mut encoded = Vec::with_capacity(values.len());
            for ((child, value), name) in children.into_iter().zip(values).zip(TUPLE_MEMBERS) {
                let value = if value.is_null_ref() {
                    JsonVal::Null
                } else {
                    run_serializer_encode(vm, child, value, config)?
                };
                encoded.push((name.to_string(), value));
            }
            return Ok(JsonVal::Object(encoded));
        }
        // wasm: encode Map<K, V> -> JsonObject for toJsonElement() / encodeToJsonElement() / encodeToString().
        EncodeKind::Map(key_ser, val_ser) => {
            let entries: Vec<(JValue, JValue)> = match payload(vm, value) {
                Some(Native::Map(entries)) => entries.clone(),
                Some(Native::Json(JsonVal::Object(entries))) => {
                    return Ok(JsonVal::Object(entries.clone()));
                }
                _ if value.is_null_ref() => Vec::new(),
                _ => {
                    // Fallback for custom Map implementations via entrySet().
                    let entry_set = vm
                        .invoke_virtual_args(value, "entrySet", "()Ljava/util/Set;", Vec::new())
                        .map_err(nat_fatal)?;
                    let mut out = Vec::new();
                    for entry in coll_elems(vm, entry_set)? {
                        let k = vm
                            .invoke_virtual_args(
                                entry,
                                "getKey",
                                "()Ljava/lang/Object;",
                                Vec::new(),
                            )
                            .map_err(nat_fatal)?;
                        let v = vm
                            .invoke_virtual_args(
                                entry,
                                "getValue",
                                "()Ljava/lang/Object;",
                                Vec::new(),
                            )
                            .map_err(nat_fatal)?;
                        out.push((k, v));
                    }
                    out
                }
            };
            let mut encoded = Vec::with_capacity(entries.len());
            for (k, v) in entries {
                let k_val = run_serializer_encode(vm, key_ser, k, config)?;
                let k_str = jsonval_to_string(&k_val);
                let v_val = run_serializer_encode(vm, val_ser, v, config)?;
                encoded.push((k_str, v_val));
            }
            return Ok(JsonVal::Object(encoded));
        }
        EncodeKind::Guest => {}
    }

    let encoder = json_encoder(vm, config)?;
    invoke_serialize(vm, serializer, encoder, value)?;
    let produced = match payload(vm, encoder) {
        Some(Native::JsonEncoder {
            value: Some(value), ..
        }) => Some(value.clone()),
        Some(Native::JsonEncoderWithConfig {
            value: Some(value), ..
        }) => Some(value.clone()),
        _ => None,
    };
    match produced {
        Some(value) => Ok(value),
        None => Err(nat_fatal(JvmError::Resolution(
            "serializer produced no JSON value".into(),
        ))),
    }
}

// ---------------------------------------------------------------------------
// Json / Okio entry points
// ---------------------------------------------------------------------------

/// `Json.decodeFromJsonElement(strategy, element)`.
pub(crate) fn json_decode_from_json_element(vm: &mut Vm, args: &[JValue]) -> R {
    let module = json_module_of(vm, args[0]);
    let config = json_config_of(vm, args[0]);
    run_serializer(vm, args[1], args[2], module, config)
}

/// `Json.decodeFromString(strategy, text)`.
pub(crate) fn json_decode_from_string(vm: &mut Vm, args: &[JValue]) -> R {
    if crate::vm::trace_enabled() {
        eprintln!("DEXVM_TRACE native json_decode_from_string");
    }
    let text = jstr(vm, args[2])?;
    let config = json_config_of(vm, args[0]);
    let val = parse_json_with(&text, config.lenient, config.allow_trailing_comma).map_err(|e| {
        // wasm: show the input excerpt; the parser is stricter than kotlinx.
        log::warn!(
            "json decode failed: {e} :: input={:?}",
            text.chars().take(200).collect::<String>()
        );
        decoding_err(vm, format!("json: {e}"))
    })?;
    let module = json_module_of(vm, args[0]);
    let node = alloc_json_node(vm, &val)?;
    run_serializer(vm, args[1], node, module, config)
}

/// `Json.encodeToString(strategy, value)`.
pub(crate) fn json_encode_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let text = encode_json_text(vm, args[0], args[1], args[2])?;
    Ok(new_str(vm, &text))
}

fn encode_json_text(
    vm: &mut Vm,
    json: JValue,
    serializer: JValue,
    value: JValue,
) -> Result<String, NatErr> {
    let config = json_config_of(vm, json);
    let value = run_serializer_encode(vm, serializer, value, config)?;
    if !config.allow_special_floating_point_values && !is_finite(&value) {
        let class = "Lkotlinx/serialization/json/JsonEncodingException;";
        let message = "Unexpected special floating-point value";
        return Err(NatErr::Throw(vm.throwable_of(class, message)));
    }
    if !config.pretty_print {
        return Ok(jsonval_to_json(&value));
    }
    let mut out = String::new();
    push_pretty(&mut out, &value, 0);
    Ok(out)
}

fn is_finite(value: &JsonVal) -> bool {
    match value {
        JsonVal::Double(d) => d.is_finite(),
        JsonVal::Array(items) => items.iter().all(is_finite),
        JsonVal::Object(entries) => entries.iter().all(|(_, value)| is_finite(value)),
        _ => true,
    }
}

/// `prettyPrint`: four spaces per level, empty containers on one line.
fn push_pretty(out: &mut String, value: &JsonVal, depth: usize) {
    let (open, close, len) = match value {
        JsonVal::Array(items) if !items.is_empty() => ('[', ']', items.len()),
        JsonVal::Object(entries) if !entries.is_empty() => ('{', '}', entries.len()),
        other => return out.push_str(&jsonval_to_json(other)),
    };
    out.push(open);
    for index in 0..len {
        if index > 0 {
            out.push(',');
        }
        out.push('\n');
        out.push_str(&"    ".repeat(depth + 1));
        match value {
            JsonVal::Array(items) => push_pretty(out, &items[index], depth + 1),
            JsonVal::Object(entries) => {
                let (key, value) = &entries[index];
                out.push_str(&jsonval_to_json(&JsonVal::Str(key.clone())));
                out.push_str(": ");
                push_pretty(out, value, depth + 1);
            }
            _ => {}
        }
    }
    out.push('\n');
    out.push_str(&"    ".repeat(depth));
    out.push(close);
}

/// `Json.encodeToJsonElement(strategy, value)`.
pub(crate) fn json_encode_to_json_element(vm: &mut Vm, args: &[JValue]) -> R {
    let config = json_config_of(vm, args[0]);
    let value = run_serializer_encode(vm, args[1], args[2], config)?;
    alloc_json_node(vm, &value)
}

/// `OkioStreamsKt.decodeFromBufferedSource(json, strategy, source)` — reads
/// the buffered source to the end and decodes it.
pub(crate) fn okio_decode_from_buffered_source(vm: &mut Vm, args: &[JValue]) -> R {
    let (bytes, pos) = match payload(vm, args[2]) {
        Some(Native::OkioBuf { bytes, pos }) => (bytes.clone(), *pos),
        _ => return Err(npe(vm)),
    };
    let text = String::from_utf8_lossy(&bytes[pos..]);
    let config = json_config_of(vm, args[0]);
    let val = parse_json_with(&text, config.lenient, config.allow_trailing_comma)
        .map_err(|e| decoding_err(vm, format!("json: {e}")))?;
    let module = json_module_of(vm, args[0]);
    let node = alloc_json_node(vm, &val)?;
    run_serializer(vm, args[1], node, module, config)
}

/// `OkioStreamsKt.encodeToBufferedSink(json, strategy, value, sink)`.
pub(crate) fn okio_encode_to_buffered_sink(vm: &mut Vm, args: &[JValue]) -> R {
    let text = encode_json_text(vm, args[0], args[1], args[2])?;
    sink_bytes(vm, args[3])?.extend_from_slice(text.as_bytes());
    Ok(JValue::Null)
}

/// `JsonElement$Companion.serializer()` — the JsonElement serializer marker.
pub(crate) fn json_element_companion_serializer(vm: &mut Vm, _args: &[JValue]) -> R {
    // KSerializer (not DeserializationStrategy) so guest `check-cast` to
    // SerializationStrategy succeeds: KSerializer implements both.
    alloc(
        vm,
        "Lkotlinx/serialization/KSerializer;",
        Native::JsonElementSerializer,
    )
}

/// Lazy materializer for the `JsonElement.Companion` static field.
/// wasm: `kotlinx.serialization.json.Json.Default` singleton. 1.6-era
/// extensions read it as a static field before calling encode/decode; the
/// instance itself is opaque (the Json* natives above do the work).
pub(crate) fn lazy_json_default(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlinx/serialization/json/Json$Default;",
        Native::JsonWithModule {
            module: None,
            config: JsonConfig::default(),
        },
    )
    .unwrap_or(JValue::Null)
}

pub(crate) fn lazy_json_element_companion(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlinx/serialization/json/JsonElement$Companion;",
        Native::Opaque,
    )
    .unwrap_or(JValue::Null)
}

/// Lazy materializer for the `JsonObject.Companion` static field.
pub(crate) fn lazy_json_object_companion(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlinx/serialization/json/JsonObject$Companion;",
        Native::Opaque,
    )
    .unwrap_or(JValue::Null)
}

/// Lazy materializer for the `JsonArray.Companion` static field.
pub(crate) fn lazy_json_array_companion(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlinx/serialization/json/JsonArray$Companion;",
        Native::Opaque,
    )
    .unwrap_or(JValue::Null)
}

/// Lazy materializer for the `JsonPrimitive.Companion` static field.
pub(crate) fn lazy_json_primitive_companion(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlinx/serialization/json/JsonPrimitive$Companion;",
        Native::Opaque,
    )
    .unwrap_or(JValue::Null)
}

/// `OkioZstd.zstdDecompress(source)` / `zstdCompress(sink)` — identity: the
/// cache stores plain JSON (this VM never writes zstd frames).
pub(crate) fn zstd_identity(vm: &mut Vm, args: &[JValue]) -> R {
    let _ = vm;
    Ok(args[0])
}


pub(crate) fn image_decoder_recycle(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

// ---------------------------------------------------------------------------
// StreamingJsonDecoder (Decoder / CompositeDecoder)
// ---------------------------------------------------------------------------

fn decoder_config(vm: &Vm, dec: JValue) -> JsonConfig {
    match payload(vm, dec) {
        Some(Native::JsonDecoder { config, .. }) => *config,
        _ => JsonConfig::default(),
    }
}

/// `Decoder.beginStructure(descriptor)` — the host decoder is reused across
/// nesting levels, like kotlinx's StreamingJsonDecoder.
pub(crate) fn dec_begin_structure(vm: &mut Vm, args: &[JValue]) -> R {
    if crate::vm::trace_enabled() {
        eprintln!("DEXVM_TRACE native dec_begin_structure");
    }
    let element = match payload(vm, args[0]) {
        Some(Native::JsonDecoder { element, .. }) => *element,
        _ => return Err(npe(vm)),
    };
    let kind = descriptor_kind_desc(vm, args[1]);
    let is_object = matches!(
        payload(vm, element),
        Some(Native::Json(JsonVal::Object(_)))
    );
    if !is_object
        && matches!(
            kind,
            "Lkotlinx/serialization/descriptors/StructureKind$CLASS;"
                | "Lkotlinx/serialization/descriptors/StructureKind$OBJECT;"
                | "Lkotlinx/serialization/descriptors/StructureKind$MAP;"
        )
    {
        let name = descriptor_name(vm, args[1]);
        return Err(decoding_err(
            vm,
            format!("Expected JSON object for {name}"),
        ));
    }
    if let Some(Native::JsonDecoder { index, .. }) = payload_mut(vm, args[0]) {
        *index = 0;
    }
    Ok(args[0])
}

/// `CompositeDecoder.decodeSequentially()`. A sequential decode tells the
/// generated serializer that every element is present, so properties missing
/// from the JSON would never get their default values.
pub(crate) fn dec_decode_sequentially(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(0))
}

fn element_is_nullable(vm: &mut Vm, descriptor: JValue, index: usize) -> Result<bool, NatErr> {
    let element = descriptor_get_element_descriptor(vm, &[descriptor, JValue::Int(index as i32)])?;
    let nullable = inv_virt(vm, element, "isNullable", "()Z", &[])?;
    Ok(int_of(vm, nullable) != 0)
}

/// `coerceInputValues`: whether the member stands for the element's default,
/// because it is null or an unknown enum constant.
fn is_unusable(
    vm: &mut Vm,
    object: JValue,
    key: &str,
    descriptor: JValue,
    index: usize,
    is_optional: bool,
    config: JsonConfig,
) -> Result<bool, NatErr> {
    let member = match payload(vm, object) {
        Some(Native::Json(JsonVal::Object(members))) => {
            members.iter().find(|(name, _)| name == key).map(|(_, v)| v.clone())
        }
        _ => None,
    };
    let text = match member {
        Some(JsonVal::Null) => {
            return Ok(is_optional && !element_is_nullable(vm, descriptor, index)?)
        }
        Some(JsonVal::Str(text)) => text,
        _ => return Ok(false),
    };
    let element = descriptor_get_element_descriptor(vm, &[descriptor, JValue::Int(index as i32)])?;
    if descriptor_kind_desc(vm, element) != "Lkotlinx/serialization/descriptors/SerialKind$ENUM;"
        || descriptor_elements(vm, element).contains(&text)
    {
        return Ok(false);
    }
    Ok(is_optional || (!config.explicit_nulls && element_is_nullable(vm, descriptor, index)?))
}

/// `CompositeDecoder.decodeElementIndex(descriptor)`: the descriptor indexes of
/// the JSON members in order, then of absent elements that decode as null, and
/// finally -1. The generated code reports missing fields itself.
pub(crate) fn dec_decode_element_index(vm: &mut Vm, args: &[JValue]) -> R {
    let (element, start, config) = match payload(vm, args[0]) {
        Some(Native::JsonDecoder {
            element,
            index,
            config,
            ..
        }) => (*element, *index as usize, *config),
        _ => return Err(npe(vm)),
    };
    let keys: Vec<String> = match payload(vm, element) {
        Some(Native::Json(JsonVal::Object(members))) => {
            members.iter().map(|(key, _)| key.clone()).collect()
        }
        _ => Vec::new(),
    };
    let elements = descriptor_elements(vm, args[1]);
    let optional = descriptor_optional(vm, args[1]);
    let serial_name = descriptor_name(vm, args[1]);
    let alternatives: Vec<Vec<String>> = (0..elements.len())
        .map(|i| json_alternative_names(vm, args[1], i))
        .collect();
    let position = |key: &String| {
        elements.iter().position(|name| name == key).or_else(|| {
            (0..elements.len()).find(|i| {
                alternatives
                    .get(*i)
                    .map_or(false, |names| names.contains(key))
            })
        })
    };
    let mut found = None;
    let mut next = start;
    while found.is_none() && next < keys.len() + elements.len() {
        if let Some(key) = keys.get(next) {
            match position(key) {
                Some(i) => {
                    let is_optional = optional.get(i) == Some(&true);
                    let coerced = config.coerce_input_values
                        && is_unusable(vm, element, key, args[1], i, is_optional, config)?;
                    if !coerced {
                        found = Some(i);
                    }
                }
                None if !config.ignore_unknown_keys => {
                    return Err(decoding_err(
                        vm,
                        format!("Encountered an unknown key '{key}' for serial name '{serial_name}'"),
                    ));
                }
                None => {}
            }
        } else if !config.explicit_nulls {
            // An absent element that may be null and has no default is null.
            let i = next - keys.len();
            if optional.get(i) == Some(&false)
                && member_by_index(vm, element, args[1], i as i32).is_none()
                && element_is_nullable(vm, args[1], i)?
            {
                found = Some(i);
            }
        }
        next += 1;
    }
    if let Some(Native::JsonDecoder { index, .. }) = payload_mut(vm, args[0]) {
        *index = next as i32;
    }
    Ok(JValue::Int(found.map_or(-1, |i| i as i32)))
}

/// `CompositeDecoder.decodeStringElement(descriptor, index)`.
pub(crate) fn dec_decode_string_element(vm: &mut Vm, args: &[JValue]) -> R {
    if crate::vm::trace_enabled() {
        eprintln!("DEXVM_TRACE native dec_decode_string_element");
    }
    let lenient = decoder_config(vm, args[0]).lenient;
    let v = member_primitive(vm, args)?;
    match v {
        JsonVal::Str(s) => Ok(new_str(vm, &s)),
        other
            if lenient
                && matches!(
                    &other,
                    JsonVal::Int(_) | JsonVal::Double(_) | JsonVal::Number(_) | JsonVal::Bool(_)
                ) =>
        {
            Ok(new_str(vm, &jsonval_to_string(&other)))
        }
        other => Err(decoding_err(
            vm,
            format!("Expected string literal but got {}", summary_of(&other)),
        )),
    }
}

fn member_primitive(vm: &mut Vm, args: &[JValue]) -> Result<JsonVal, NatErr> {
    let element = match payload(vm, args[0]) {
        Some(Native::JsonDecoder { element, .. }) => *element,
        _ => return Err(npe(vm)),
    };
    let index = int_of(vm, args[2]);
    let found = member_by_index(vm, element, args[1], index);
    match found {
        Some(v) => Ok(v),
        None => Ok(JsonVal::Null),
    }
}

/// `CompositeDecoder.decodeIntElement(descriptor, index)`.
pub(crate) fn dec_decode_int_element(vm: &mut Vm, args: &[JValue]) -> R {
    if crate::vm::trace_enabled() {
        eprintln!("DEXVM_TRACE native dec_decode_int_element");
    }
    let v = member_primitive(vm, args)?;
    let parsed = match &v {
        JsonVal::Int(i) => i32::try_from(*i).ok(),
        JsonVal::Double(_) | JsonVal::Number(_) => json_number_to_i32(&v, false),
        JsonVal::Str(_) => json_number_to_i32(&v, true),
        _ => None,
    };
    match parsed {
        Some(n) => Ok(JValue::Int(n)),
        None => Err(decoding_err(
            vm,
            format!("Expected int literal but got {}", summary_of(&v)),
        )),
    }
}

/// `CompositeDecoder.decodeLongElement(descriptor, index)`.
pub(crate) fn dec_decode_long_element(vm: &mut Vm, args: &[JValue]) -> R {
    let v = member_primitive(vm, args)?;
    let parsed = match &v {
        JsonVal::Int(_) | JsonVal::Double(_) | JsonVal::Number(_) => {
            json_number_to_i64(&v, false)
        },
        JsonVal::Str(_) => json_number_to_i64(&v, true),
        _ => None,
    };
    match parsed {
        Some(n) => Ok(JValue::Long(n)),
        None => Err(decoding_err(
            vm,
            format!("Expected long literal but got {}", summary_of(&v)),
        )),
    }
}

/// `CompositeDecoder.decodeBooleanElement(descriptor, index)`.
pub(crate) fn dec_decode_bool_element(vm: &mut Vm, args: &[JValue]) -> R {
    let v = member_primitive(vm, args)?;
    let parsed = match &v {
        JsonVal::Bool(b) => Some(*b),
        JsonVal::Str(_) => json_bool_value(&v, true),
        _ => None,
    };
    match parsed {
        Some(b) => Ok(JValue::Int(i32::from(b))),
        None => Err(decoding_err(
            vm,
            format!("Expected boolean literal but got {}", summary_of(&v)),
        )),
    }
}

/// `CompositeDecoder.decodeFloatElement(descriptor, index)`.
pub(crate) fn dec_decode_float_element(vm: &mut Vm, args: &[JValue]) -> R {
    let v = member_primitive(vm, args)?;
    let parsed = match &v {
        JsonVal::Int(_) | JsonVal::Double(_) | JsonVal::Number(_) => {
            json_number_to_f32(&v, false)
        },
        JsonVal::Str(_) => json_number_to_f32(&v, true),
        _ => None,
    };
    match parsed {
        Some(n) => Ok(JValue::Float(n)),
        None => Err(decoding_err(
            vm,
            format!("Expected float literal but got {}", summary_of(&v)),
        )),
    }
}

/// `CompositeDecoder.decodeDoubleElement(descriptor, index)`.
pub(crate) fn dec_decode_double_element(vm: &mut Vm, args: &[JValue]) -> R {
    let v = member_primitive(vm, args)?;
    let parsed = match &v {
        JsonVal::Int(_) | JsonVal::Double(_) | JsonVal::Number(_) => {
            json_number_to_f64(&v, false)
        },
        JsonVal::Str(_) => json_number_to_f64(&v, true),
        _ => None,
    };
    match parsed {
        Some(n) => Ok(JValue::Double(n)),
        None => Err(decoding_err(
            vm,
            format!("Expected double literal but got {}", summary_of(&v)),
        )),
    }
}

/// `CompositeDecoder.decodeCollectionSize(descriptor)`.
pub(crate) fn dec_decode_collection_size(vm: &mut Vm, args: &[JValue]) -> R {
    let element = match payload(vm, args[0]) {
        Some(Native::JsonDecoder { element, .. }) => *element,
        _ => return Err(npe(vm)),
    };
    let n = match payload(vm, element) {
        Some(Native::Json(JsonVal::Array(items))) => items.len(),
        Some(_) => return Err(decoding_err(vm, "Expected JSON array for collection")),
        _ => 0,
    };
    Ok(JValue::Int(n as i32))
}

/// `CompositeDecoder.decodeSerializableElement(descriptor, index, serializer,
/// previous)`.
pub(crate) fn dec_decode_serializable_element(vm: &mut Vm, args: &[JValue]) -> R {
    if crate::vm::trace_enabled() {
        eprintln!("DEXVM_TRACE native dec_decode_serializable_element");
    }
    let (element, module, config) = match payload(vm, args[0]) {
        Some(Native::JsonDecoder {
            element,
            module,
            config,
            ..
        }) => (*element, *module, *config),
        _ => return Err(npe(vm)),
    };
    let index = int_of(vm, args[2]);
    let Some(child) = member_by_index(vm, element, args[1], index) else {
        return Ok(JValue::Null);
    };
    if crate::vm::trace_enabled() {
        eprintln!(
            "DEXVM_TRACE decodeSerializableElement idx={index} child={:?}",
            summary_of(&child)
        );
    }
    let child_node = alloc_json_node(vm, &child)?;
    run_serializer(vm, args[3], child_node, module, config)
}

/// `CompositeDecoder.decodeNullableSerializableElement(...)` — null members
/// decode to null, otherwise forwards to the non-null path.
pub(crate) fn dec_decode_nullable_serializable_element(vm: &mut Vm, args: &[JValue]) -> R {
    if crate::vm::trace_enabled() {
        eprintln!("DEXVM_TRACE native dec_decode_nullable_serializable_element");
    }
    let (element, module, config) = match payload(vm, args[0]) {
        Some(Native::JsonDecoder {
            element,
            module,
            config,
            ..
        }) => (*element, *module, *config),
        _ => return Err(npe(vm)),
    };
    let index = int_of(vm, args[2]);
    let Some(child) = member_by_index(vm, element, args[1], index) else {
        return Ok(JValue::Null);
    };
    if matches!(child, JsonVal::Null) {
        return Ok(JValue::Null);
    }
    let child_node = alloc_json_node(vm, &child)?;
    run_serializer(vm, args[3], child_node, module, config)
}

/// `CompositeDecoder.endStructure(descriptor)`.
pub(crate) fn dec_end_structure(_vm: &mut Vm, _args: &[JValue]) -> R {
    if crate::vm::trace_enabled() {
        eprintln!("DEXVM_TRACE native dec_end_structure");
    }
    Ok(JValue::Null)
}

/// `CompositeDecoder.decodeJsonElement()` (Decoder extension) — returns the
/// element currently being decoded.
pub(crate) fn dec_decode_json_element(vm: &mut Vm, args: &[JValue]) -> R {
    if crate::vm::trace_enabled() {
        eprintln!("DEXVM_TRACE native dec_decode_json_element");
    }
    let element = match payload(vm, args[0]) {
        Some(Native::JsonDecoder { element, .. }) => *element,
        _ => return Err(npe(vm)),
    };
    Ok(element)
}

/// `decodeInline` / `encodeInline`: a value class is read and written as the
/// value it wraps.
fn coder_inline(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}

fn dec_decode_inline_element(vm: &mut Vm, args: &[JValue]) -> R {
    let (element, module, config) = match payload(vm, args[0]) {
        Some(Native::JsonDecoder {
            element,
            module,
            config,
            ..
        }) => (*element, *module, *config),
        _ => return Err(npe(vm)),
    };
    let index = int_of(vm, args[2]);
    let member = member_by_index(vm, element, args[1], index).unwrap_or(JsonVal::Null);
    let node = alloc_json_node(vm, &member)?;
    json_decoder(vm, node, module, config)
}

/// `SealedClassSerializer(serialName, baseClass, subclasses, serializers, classAnnotations)`.
fn sealed_serializer_init(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    let classes = coll_elems(vm, args[3])?;
    let serializers = coll_elems(vm, args[4])?;
    let mut discriminator = None;
    if let Some(annotations) = args.get(5).filter(|a| !a.is_null_ref()) {
        let marker = vm
            .ensure_class_by_desc("Lkotlinx/serialization/json/JsonClassDiscriminator;")
            .map_err(nat_fatal)?;
        for annotation in coll_elems(vm, *annotations)? {
            let class = obj_class(vm, annotation.as_obj());
            if vm.is_assignable(class, marker).map_err(nat_fatal)? {
                let sig = "()Ljava/lang/String;";
                let value = inv_virt(vm, annotation, "discriminator", sig, &[])?;
                discriminator = Some(jstr(vm, value)?);
            }
        }
    }
    vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::SealedSerializer {
        name,
        classes,
        serializers,
        discriminator,
    });
    Ok(JValue::Null)
}

fn json_element_serializer_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        Native::SerialDescriptor {
            name: "kotlinx.serialization.json.JsonElement".into(),
            elements: Vec::new(),
            element_annotations: Vec::new(),
            optional: Vec::new(),
            kind_desc: "Lkotlinx/serialization/descriptors/PolymorphicKind$SEALED;",
            owner: args[0],
        },
    )
}

fn sealed_serializer_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::SealedSerializer { name, .. }) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    let name = name.clone();
    alloc(
        vm,
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        Native::SerialDescriptor {
            name,
            elements: vec!["type".into(), "value".into()],
            element_annotations: vec![Vec::new(), Vec::new()],
            optional: vec![false, false],
            kind_desc: "Lkotlinx/serialization/descriptors/PolymorphicKind$SEALED;",
            owner: args[0],
        },
    )
}

fn sealed_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::SealedSerializer {
        name,
        serializers,
        discriminator,
        ..
    }) = payload(vm, args[0])
    else {
        return Err(npe(vm));
    };
    let base = name.clone();
    let serializers = serializers.clone();
    let key = discriminator.clone().unwrap_or_else(|| "type".into());
    let (element, module, config) = match payload(vm, args[1]) {
        Some(Native::JsonDecoder {
            element,
            module,
            config,
            ..
        }) => (*element, *module, *config),
        _ => return Err(npe(vm)),
    };
    let Some(Native::Json(JsonVal::Object(mut members))) = payload(vm, element).cloned() else {
        return Err(decoding_err(vm, format!("Expected JsonObject for {base}")));
    };
    let kind = members.iter().position(|(name, _)| *name == key);
    let kind = kind.map(|index| jsonval_to_string(&members.remove(index).1));
    let Some(kind) = kind else {
        let message = format!("Class discriminator was missing and no default serializers were registered in the polymorphic scope of '{base}'");
        return Err(decoding_err(vm, message));
    };
    for serializer in serializers {
        if serializer_descriptor_name(vm, serializer)? == kind {
            let node = alloc_json_node(vm, &JsonVal::Object(members))?;
            return run_serializer(vm, serializer, node, module, config);
        }
    }
    let message = format!("Serializer for subclass '{kind}' is not found in the polymorphic scope of '{base}'");
    Err(decoding_err(vm, message))
}

fn sealed_serializer_serialize(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::SealedSerializer {
        name,
        classes,
        serializers,
        discriminator,
    }) = payload(vm, args[0])
    else {
        return Err(npe(vm));
    };
    let base = name.clone();
    let (classes, serializers) = (classes.clone(), serializers.clone());
    let key = discriminator.clone().unwrap_or_else(|| "type".into());
    let config = encoder_config(vm, args[1]);
    let class = obj_class(vm, args[2].as_obj());
    for (candidate, serializer) in classes.into_iter().zip(serializers) {
        if !matches!(payload(vm, candidate), Some(Native::ClassObj(ClassOrPrim::Class(c))) if *c == class) {
            continue;
        }
        let kind = serializer_descriptor_name(vm, serializer)?;
        let mut value = run_serializer_encode(vm, serializer, args[2], config)?;
        if let JsonVal::Object(members) = &mut value {
            members.insert(0, (key, JsonVal::Str(kind)));
        }
        return encoder_set_value(vm, args[1], value);
    }
    let class = vm.class_desc_str(class);
    let message = format!("Serializer for subclass '{class}' is not found in the polymorphic scope of '{base}'");
    Err(serialization_err(vm, message))
}

/// `ObjectSerializer(serialName, instance, annotations)`: `object`s have no
/// members.
fn object_serializer_init(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::SealedSerializer {
        name,
        classes: vec![args[2]],
        serializers: Vec::new(),
        discriminator: None,
    });
    Ok(JValue::Null)
}

fn object_serializer_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::SealedSerializer { name, .. }) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    let name = name.clone();
    alloc(
        vm,
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        Native::SerialDescriptor {
            name,
            elements: Vec::new(),
            element_annotations: Vec::new(),
            optional: Vec::new(),
            kind_desc: "Lkotlinx/serialization/descriptors/StructureKind$OBJECT;",
            owner: args[0],
        },
    )
}

fn object_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::SealedSerializer { classes, .. }) => Ok(classes[0]),
        _ => Err(npe(vm)),
    }
}

fn object_serializer_serialize(vm: &mut Vm, args: &[JValue]) -> R {
    encoder_set_value(vm, args[1], JsonVal::Object(Vec::new()))
}

/// Top-level `Decoder.decodeString()`.
pub(crate) fn dec_decode_string(vm: &mut Vm, args: &[JValue]) -> R {
    let (element, config) = match payload(vm, args[0]) {
        Some(Native::JsonDecoder { element, config, .. }) => (*element, *config),
        _ => return Err(npe(vm)),
    };
    let v = match payload(vm, element) {
        Some(Native::Json(v)) => v.clone(),
        _ => return Err(npe(vm)),
    };
    match v {
        JsonVal::Str(s) => Ok(new_str(vm, &s)),
        other
            if config.lenient
                && matches!(
                    &other,
                    JsonVal::Int(_) | JsonVal::Double(_) | JsonVal::Number(_) | JsonVal::Bool(_)
                ) =>
        {
            Ok(new_str(vm, &jsonval_to_string(&other)))
        }
        other => Err(decoding_err(
            vm,
            format!("Expected string literal but got {}", summary_of(&other)),
        )),
    }
}

/// Top-level `Decoder.decodeInt()`.
pub(crate) fn dec_decode_int(vm: &mut Vm, args: &[JValue]) -> R {
    let (element, config) = match payload(vm, args[0]) {
        Some(Native::JsonDecoder { element, config, .. }) => (*element, *config),
        _ => return Err(npe(vm)),
    };
    let v = match payload(vm, element) {
        Some(Native::Json(v)) => v.clone(),
        _ => return Err(npe(vm)),
    };
    let parsed = match &v {
        JsonVal::Int(i) => i32::try_from(*i).ok(),
        JsonVal::Double(_) | JsonVal::Number(_) => json_number_to_i32(&v, false),
        JsonVal::Str(_) if config.lenient => json_number_to_i32(&v, true),
        _ => None,
    };
    match parsed {
        Some(n) => Ok(JValue::Int(n)),
        None => Err(decoding_err(
            vm,
            format!("Expected int literal but got {}", summary_of(&v)),
        )),
    }
}

// ---------------------------------------------------------------------------
// StreamingJsonEncoder (Encoder / CompositeEncoder)
// ---------------------------------------------------------------------------

/// A `Float`, which prints with the digits a float needs.
fn json_float(value: f32) -> JsonVal {
    if value.is_finite() {
        JsonVal::number(&fmt_f32(value)).unwrap_or(JsonVal::Null)
    } else {
        JsonVal::Double(f64::from(value))
    }
}

fn encoder_config(vm: &Vm, encoder: JValue) -> JsonConfig {
    match payload(vm, encoder) {
        Some(Native::JsonEncoderWithConfig { config, .. }) => *config,
        _ => JsonConfig::default(),
    }
}

pub(crate) fn enc_begin_structure(vm: &mut Vm, args: &[JValue]) -> R {
    let cleared = match payload_mut(vm, args[0]) {
        Some(Native::JsonEncoder { value, elements })
        | Some(Native::JsonEncoderWithConfig {
            value, elements, ..
        }) => {
            *value = None;
            elements.clear();
            true
        }
        _ => false,
    };
    if !cleared {
        return Err(npe(vm));
    }
    Ok(args[0])
}

fn descriptor_element_name(vm: &Vm, descriptor: JValue, index: i32) -> String {
    descriptor_elements(vm, descriptor)
        .get(index.max(0) as usize)
        .cloned()
        .unwrap_or_else(|| index.to_string())
}

fn encoder_push_member(vm: &mut Vm, args: &[JValue], value: JsonVal) -> R {
    let name = descriptor_element_name(vm, args[1], int_of(vm, args[2]));
    let pushed = match payload_mut(vm, args[0]) {
        Some(Native::JsonEncoder { elements, .. })
        | Some(Native::JsonEncoderWithConfig { elements, .. }) => {
            elements.push((name, value));
            true
        }
        _ => false,
    };
    if !pushed {
        return Err(npe(vm));
    }
    Ok(JValue::Null)
}

pub(crate) fn enc_encode_string_element(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[3])?;
    encoder_push_member(vm, args, JsonVal::Str(value))
}

pub(crate) fn enc_encode_int_element(vm: &mut Vm, args: &[JValue]) -> R {
    encoder_push_member(vm, args, JsonVal::Int(i64::from(int_of(vm, args[3]))))
}

pub(crate) fn enc_encode_long_element(vm: &mut Vm, args: &[JValue]) -> R {
    encoder_push_member(vm, args, JsonVal::Int(long_of(vm, args[3])))
}

pub(crate) fn enc_encode_bool_element(vm: &mut Vm, args: &[JValue]) -> R {
    encoder_push_member(vm, args, JsonVal::Bool(bool_of(vm, args[3])))
}

pub(crate) fn enc_encode_float_element(vm: &mut Vm, args: &[JValue]) -> R {
    encoder_push_member(vm, args, json_float(float_of(vm, args[3])))
}

pub(crate) fn enc_encode_double_element(vm: &mut Vm, args: &[JValue]) -> R {
    encoder_push_member(vm, args, JsonVal::Double(double_of(vm, args[3])))
}

pub(crate) fn enc_encode_serializable_element(vm: &mut Vm, args: &[JValue]) -> R {
    let config = encoder_config(vm, args[0]);
    let value = run_serializer_encode(vm, args[3], args[4], config)?;
    encoder_push_member(vm, args, value)
}

pub(crate) fn enc_encode_nullable_serializable_element(vm: &mut Vm, args: &[JValue]) -> R {
    if args[4].is_null_ref() {
        let config = encoder_config(vm, args[0]);
        if !config.explicit_nulls {
            return Ok(JValue::Null);
        }
        return encoder_push_member(vm, args, JsonVal::Null);
    }
    enc_encode_serializable_element(vm, args)
}

pub(crate) fn enc_should_encode_element_default(vm: &mut Vm, args: &[JValue]) -> R {
    let config = encoder_config(vm, args[0]);
    Ok(JValue::Int(i32::from(config.encode_defaults)))
}

pub(crate) fn enc_end_structure(vm: &mut Vm, args: &[JValue]) -> R {
    let ended = match payload_mut(vm, args[0]) {
        Some(Native::JsonEncoder { value, elements })
        | Some(Native::JsonEncoderWithConfig {
            value, elements, ..
        }) => {
            *value = Some(JsonVal::Object(std::mem::take(elements)));
            true
        }
        _ => false,
    };
    if !ended {
        return Err(npe(vm));
    }
    Ok(JValue::Null)
}

fn encoder_set_value(vm: &mut Vm, encoder: JValue, value: JsonVal) -> R {
    let set = match payload_mut(vm, encoder) {
        Some(Native::JsonEncoder { value: slot, .. })
        | Some(Native::JsonEncoderWithConfig { value: slot, .. }) => {
            *slot = Some(value);
            true
        }
        _ => false,
    };
    if !set {
        return Err(npe(vm));
    }
    Ok(JValue::Null)
}

pub(crate) fn enc_encode_string(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[1])?;
    encoder_set_value(vm, args[0], JsonVal::Str(value))
}

pub(crate) fn enc_encode_int(vm: &mut Vm, args: &[JValue]) -> R {
    encoder_set_value(vm, args[0], JsonVal::Int(i64::from(int_of(vm, args[1]))))
}

pub(crate) fn enc_encode_long(vm: &mut Vm, args: &[JValue]) -> R {
    encoder_set_value(vm, args[0], JsonVal::Int(long_of(vm, args[1])))
}

pub(crate) fn enc_encode_bool(vm: &mut Vm, args: &[JValue]) -> R {
    encoder_set_value(vm, args[0], JsonVal::Bool(bool_of(vm, args[1])))
}

pub(crate) fn enc_encode_float(vm: &mut Vm, args: &[JValue]) -> R {
    encoder_set_value(vm, args[0], json_float(float_of(vm, args[1])))
}

pub(crate) fn enc_encode_double(vm: &mut Vm, args: &[JValue]) -> R {
    encoder_set_value(vm, args[0], JsonVal::Double(double_of(vm, args[1])))
}

/// `BuiltinSerializersKt.getNullable(serializer)` — wraps the serializer so
/// descriptor.isNullable is true and null JSON elements round-trip.
pub(crate) fn builtin_get_nullable(vm: &mut Vm, args: &[JValue]) -> R {
    let inner = args[0];
    if inner.is_null_ref() {
        return Ok(JValue::Null);
    }
    if matches!(payload(vm, inner), Some(Native::NullableSerializer { .. })) {
        return Ok(inner);
    }
    alloc(
        vm,
        "Lkotlinx/serialization/internal/NullableSerializer;",
        Native::NullableSerializer { inner },
    )
}

fn nullable_serializer_inner(vm: &Vm, serializer: JValue) -> Option<JValue> {
    match payload(vm, serializer) {
        Some(Native::NullableSerializer { inner }) => Some(*inner),
        _ => None,
    }
}

fn nullable_serializer_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    let inner = match nullable_serializer_inner(vm, args[0]) {
        Some(inner) => inner,
        None => return Err(npe(vm)),
    };
    let inner_desc = serializer_get_descriptor(vm, inner)?;
    nullable_descriptor(vm, inner_desc)
}

fn nullable_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    let inner = match nullable_serializer_inner(vm, args[0]) {
        Some(inner) => inner,
        None => return Err(npe(vm)),
    };
    let is_null = match payload(vm, args[1]) {
        Some(Native::JsonDecoder { element, .. }) => matches!(
            payload(vm, *element),
            Some(Native::Json(JsonVal::Null))
        ),
        _ => false,
    };
    if is_null {
        return Ok(JValue::Null);
    }
    invoke_deserialize(vm, inner, args[1])
}

fn nullable_serializer_serialize(vm: &mut Vm, args: &[JValue]) -> R {
    let inner = match nullable_serializer_inner(vm, args[0]) {
        Some(inner) => inner,
        None => return Err(npe(vm)),
    };
    let value = args.get(2).copied().unwrap_or(JValue::Null);
    if value.is_null_ref() {
        let is_json_encoder = matches!(
            payload(vm, args[1]),
            Some(Native::JsonEncoder { .. }) | Some(Native::JsonEncoderWithConfig { .. })
        );
        if is_json_encoder {
            return encoder_set_value(vm, args[1], JsonVal::Null);
        }
        return inv_virt(vm, args[1], "encodeNull", "()V", &[]).map(|_| JValue::Null);
    }
    invoke_serialize(vm, inner, args[1], value)?;
    Ok(JValue::Null)
}

/// `throwMissingFieldException(seen, golden, descriptor)`: `golden` has a bit
/// for every element that must be there.
pub(crate) fn throw_missing_field(vm: &mut Vm, args: &[JValue]) -> R {
    let missing = !int_of(vm, args[0]) & int_of(vm, args[1]);
    let names: Vec<String> = descriptor_elements(vm, args[2])
        .into_iter()
        .take(32)
        .enumerate()
        .filter(|(index, _)| missing & (1 << index) != 0)
        .map(|(_, name)| name)
        .collect();
    let serial_name = descriptor_name(vm, args[2]);
    let message = match names.as_slice() {
        [name] => format!(
            "Field '{name}' is required for type with serial name '{serial_name}', but it was missing"
        ),
        names => format!(
            "Fields [{}] are required for type with serial name '{serial_name}', but they were missing",
            names.join(", ")
        ),
    };
    let class = "Lkotlinx/serialization/MissingFieldException;";
    Err(NatErr::Throw(vm.throwable_of(class, message)))
}

fn lazy_primitive_serializer(vm: &mut Vm, desc: &str, kind: PrimitiveSerializerKind) -> JValue {
    alloc(vm, desc, Native::PrimitiveSerializer(kind)).unwrap_or(JValue::Null)
}

pub(crate) fn lazy_string_serializer(vm: &mut Vm) -> JValue {
    lazy_primitive_serializer(
        vm,
        "Lkotlinx/serialization/internal/StringSerializer;",
        PrimitiveSerializerKind::String,
    )
}

pub(crate) fn lazy_instant_serializer(vm: &mut Vm) -> JValue {
    lazy_primitive_serializer(
        vm,
        "Lkotlinx/serialization/internal/InstantSerializer;",
        PrimitiveSerializerKind::Instant,
    )
}

pub(crate) fn lazy_int_serializer(vm: &mut Vm) -> JValue {
    lazy_primitive_serializer(
        vm,
        "Lkotlinx/serialization/internal/IntSerializer;",
        PrimitiveSerializerKind::Int,
    )
}

pub(crate) fn lazy_long_serializer(vm: &mut Vm) -> JValue {
    lazy_primitive_serializer(
        vm,
        "Lkotlinx/serialization/internal/LongSerializer;",
        PrimitiveSerializerKind::Long,
    )
}

/// `BooleanSerializer`: the VM models booleans as 0/1 ints, so the Int
/// conversion is the right one on both decode and encode paths.
pub(crate) fn lazy_boolean_serializer(vm: &mut Vm) -> JValue {
    lazy_primitive_serializer(
        vm,
        "Lkotlinx/serialization/internal/BooleanSerializer;",
        PrimitiveSerializerKind::Int,
    )
}

pub(crate) fn lazy_float_serializer(vm: &mut Vm) -> JValue {
    lazy_primitive_serializer(
        vm,
        "Lkotlinx/serialization/internal/FloatSerializer;",
        PrimitiveSerializerKind::Float,
    )
}

pub(crate) fn lazy_double_serializer(vm: &mut Vm) -> JValue {
    lazy_primitive_serializer(
        vm,
        "Lkotlinx/serialization/internal/DoubleSerializer;",
        PrimitiveSerializerKind::Double,
    )
}

/// `IntArraySerializer`: decoding/encoding goes through the element
/// serializer, which the generic Json path handles for arrays.
pub(crate) fn lazy_int_array_serializer(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlinx/serialization/internal/IntArraySerializer;",
        Native::Opaque,
    )
    .unwrap_or(JValue::Null)
}

// wasm: ByteArraySerializer singleton & descriptor/deserialize.
pub(crate) fn lazy_byte_array_serializer(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlinx/serialization/internal/ByteArraySerializer;",
        Native::Opaque,
    )
    .unwrap_or(JValue::Null)
}
fn byte_array_serializer_of(vm: &mut Vm, _args: &[JValue]) -> R {
    let fr = crate::vm::FieldRef {
        class_desc: vm.intern("Lkotlinx/serialization/internal/ByteArraySerializer;"),
        name: vm.intern("INSTANCE"),
        ty: vm.intern("Lkotlinx/serialization/internal/ByteArraySerializer;"),
    };
    vm.static_field_get(fr).map_err(nat_fatal)
}
fn byte_array_serializer_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        Native::SerialDescriptor {
            name: "kotlin.ByteArray".into(),
            elements: vec!["element".into()],
            element_annotations: vec![Vec::new()],
            optional: Vec::new(),
            kind_desc: "Lkotlinx/serialization/descriptors/StructureKind$LIST;",
            owner: args[0],
        },
    )
}
fn byte_array_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    let decoder = args[1];
    let desc = byte_array_serializer_descriptor(vm, &[args[0]])?;
    let JValue::Obj(dec_obj) = decoder else {
        return Err(npe(vm));
    };
    let begin_ref = MethodRef {
        name: vm.intern("beginStructure"),
        sig: vm.intern("(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/CompositeDecoder;"),
        ret: 0,
        args: Vec::new(),
        class_desc: 0,
    };
    let target = vm.resolve_target(InvokeKind::Interface, &begin_ref, Some(dec_obj), 0).map_err(nat_fatal)?;
    let comp = vm.call_target(target, vec![decoder, desc]).map_err(nat_fatal)?;
    let JValue::Obj(comp_obj) = comp else {
        return Err(npe(vm));
    };
    let idx_ref = MethodRef {
        name: vm.intern("decodeElementIndex"),
        sig: vm.intern("(Lkotlinx/serialization/descriptors/SerialDescriptor;)I"),
        ret: 0,
        args: Vec::new(),
        class_desc: 0,
    };
    let byte_ref = MethodRef {
        name: vm.intern("decodeByteElement"),
        sig: vm.intern("(Lkotlinx/serialization/descriptors/SerialDescriptor;I)B"),
        ret: 0,
        args: Vec::new(),
        class_desc: 0,
    };
    let mut out: Vec<i8> = Vec::new();
    loop {
        let t = vm.resolve_target(InvokeKind::Interface, &idx_ref, Some(comp_obj), 0).map_err(nat_fatal)?;
        let raw_idx = vm.call_target(t, vec![comp, desc]).map_err(nat_fatal)?;
        let idx = int_of(vm, raw_idx);
        if idx == -1 {
            break;
        }
        let bt = vm.resolve_target(InvokeKind::Interface, &byte_ref, Some(comp_obj), 0).map_err(nat_fatal)?;
        let raw_b = vm.call_target(bt, vec![comp, desc, JValue::Int(idx)]).map_err(nat_fatal)?;
        let b = int_of(vm, raw_b);
        out.push(b as i8);
    }
    let end_ref = MethodRef {
        name: vm.intern("endStructure"),
        sig: vm.intern("(Lkotlinx/serialization/descriptors/SerialDescriptor;)V"),
        ret: 0,
        args: Vec::new(),
        class_desc: 0,
    };
    let et = vm.resolve_target(InvokeKind::Interface, &end_ref, Some(comp_obj), 0).map_err(nat_fatal)?;
    let _ = vm.call_target(et, vec![comp, desc]).map_err(nat_fatal)?;
    alloc(vm, "[B", Native::Array(ArrayData::Byte(out)))
}
// wasm: AbstractCollectionSerializer.merge(Decoder, previous) used by ProtoBuf for repeated fields.
fn abstract_collection_serializer_merge(vm: &mut Vm, args: &[JValue]) -> R {
    let ser = args[0];
    let dec = args[1];
    let prev = args[2];
    match payload(vm, ser) {
        Some(Native::ArrayListSerializer { .. }) => {
            let mut merged = if prev.is_null_ref() {
                Vec::new()
            } else {
                coll_elems(vm, prev).unwrap_or_default()
            };
            let next = array_list_serializer_deserialize(vm, &[ser, dec])?;
            merged.extend(coll_elems(vm, next).unwrap_or_default());
            list_alloc(vm, merged)
        }
        _ => {
            let next = byte_array_serializer_deserialize(vm, &[ser, dec])?;
            if prev.is_null_ref() {
                return Ok(next);
            }
            let mut merged = match payload(vm, prev) {
                Some(Native::Array(ArrayData::Byte(b))) => b.clone(),
                _ => Vec::new(),
            };
            if let Some(Native::Array(ArrayData::Byte(b))) = payload(vm, next) {
                merged.extend_from_slice(b);
            }
            alloc(vm, "[B", Native::Array(ArrayData::Byte(merged)))
        }
    }
}

// ---------------------------------------------------------------------------
// descriptors
// ---------------------------------------------------------------------------

/// `PluginGeneratedSerialDescriptor.<init>(serialName, previous, count)`.
pub(crate) fn descriptor_init(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1]).unwrap_or_default();
    let owner = args.get(2).copied().unwrap_or(JValue::Null);
    let desc = Native::SerialDescriptor {
        name,
        elements: Vec::new(),
        element_annotations: Vec::new(),
        optional: Vec::new(),
        kind_desc: "Lkotlinx/serialization/descriptors/StructureKind$CLASS;",
        owner,
    };
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    *n = desc;
    Ok(JValue::Null)
}

/// `PluginGeneratedSerialDescriptor.addElement(name, isOptional)`.
pub(crate) fn descriptor_add_element(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1]).unwrap_or_default();
    let is_optional = int_of(vm, args[2]) != 0;
    let Some(Native::SerialDescriptor {
        elements,
        element_annotations,
        optional,
        ..
    }) = payload_mut(vm, args[0])
    else {
        return Err(npe(vm));
    };
    elements.push(name);
    optional.push(is_optional);
    // Keep the parallel per-element annotation list in sync so a following
    // `pushAnnotation` lands on this element.
    element_annotations.push(Vec::new());
    Ok(JValue::Null)
}

/// `getElementName(descriptor, index)`.
pub(crate) fn descriptor_get_element_name(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    let name = descriptor_elements(vm, args[0])
        .get(index.max(0) as usize)
        .cloned()
        .unwrap_or_default();
    Ok(new_str(vm, &name))
}

/// `getElementsCount(descriptor)`.
pub(crate) fn descriptor_get_elements_count(vm: &mut Vm, args: &[JValue]) -> R {
    let n = descriptor_elements(vm, args[0]).len();
    Ok(JValue::Int(n as i32))
}

/// `getSerialName(descriptor)`.
pub(crate) fn descriptor_get_serial_name(vm: &mut Vm, args: &[JValue]) -> R {
    let name = descriptor_name(vm, args[0]);
    Ok(new_str(vm, &name))
}

// ---------------------------------------------------------------------------
// ArrayListSerializer
// ---------------------------------------------------------------------------

/// `ArrayListSerializer.<init>(elementSerializer)`.
pub(crate) fn array_list_serializer_init(vm: &mut Vm, args: &[JValue]) -> R {
    let child = args[1];
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    *n = Native::ArrayListSerializer { child };
    Ok(JValue::Null)
}

/// `ArrayListSerializer.deserialize(decoder)` — decodes the array currently
/// under the decoder.
pub(crate) fn array_list_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[1]) {
        Some(Native::JsonDecoder {
            element,
            module,
            config,
            ..
        }) => run_serializer(vm, args[0], *element, *module, *config),
        // protobuf: consume the repeated field's consecutive wire entries.
        Some(Native::ProtoDecoder { .. }) => {
            let child = match payload(vm, args[0]) {
                Some(Native::ArrayListSerializer { child }) => *child,
                _ => return Err(npe(vm)),
            };
            crate::vm::native::proto::proto_list_deserialize(vm, args[1], child)
        }
        // wasm: generic kotlinx.serialization Decoder path (e.g. bundled ProtoBuf AbstractDecoder).
        _ => {
            let child = match payload(vm, args[0]) {
                Some(Native::ArrayListSerializer { child }) => *child,
                _ => return Err(npe(vm)),
            };
            let decoder = args[1];
            let JValue::Obj(dec_obj) = decoder else {
                return Err(npe(vm));
            };
            let desc = array_list_serializer_descriptor(vm, &[args[0]])?;
            let begin_ref = MethodRef {
                name: vm.intern("beginStructure"),
                sig: vm.intern("(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/CompositeDecoder;"),
                ret: 0,
                args: Vec::new(),
                class_desc: 0,
            };
            let target = vm.resolve_target(InvokeKind::Interface, &begin_ref, Some(dec_obj), 0).map_err(nat_fatal)?;
            let comp = vm.call_target(target, vec![decoder, desc]).map_err(nat_fatal)?;
            let JValue::Obj(comp_obj) = comp else {
                return Err(npe(vm));
            };
            let idx_ref = MethodRef {
                name: vm.intern("decodeElementIndex"),
                sig: vm.intern("(Lkotlinx/serialization/descriptors/SerialDescriptor;)I"),
                ret: 0,
                args: Vec::new(),
                class_desc: 0,
            };
            let elem_ref = MethodRef {
                name: vm.intern("decodeSerializableElement"),
                sig: vm.intern("(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;"),
                ret: 0,
                args: Vec::new(),
                class_desc: 0,
            };
            let mut items = Vec::new();
            loop {
                let t = vm.resolve_target(InvokeKind::Interface, &idx_ref, Some(comp_obj), 0).map_err(nat_fatal)?;
                let raw_idx = vm.call_target(t, vec![comp, desc]).map_err(nat_fatal)?;
                let idx = int_of(vm, raw_idx);
                if idx == -1 {
                    break;
                }
                let et = vm.resolve_target(InvokeKind::Interface, &elem_ref, Some(comp_obj), 0).map_err(nat_fatal)?;
                let elem = vm.call_target(et, vec![comp, desc, JValue::Int(idx), child, JValue::Null]).map_err(nat_fatal)?;
                items.push(elem);
            }
            let end_ref = MethodRef {
                name: vm.intern("endStructure"),
                sig: vm.intern("(Lkotlinx/serialization/descriptors/SerialDescriptor;)V"),
                ret: 0,
                args: Vec::new(),
                class_desc: 0,
            };
            let et = vm.resolve_target(InvokeKind::Interface, &end_ref, Some(comp_obj), 0).map_err(nat_fatal)?;
            let _ = vm.call_target(et, vec![comp, desc]).map_err(nat_fatal)?;
            list_alloc(vm, items)
        }
    }
}

// ---------------------------------------------------------------------------
// serializer construction / JsonElement builders
// ---------------------------------------------------------------------------

/// Shared no-op `<init>` for serializer shim classes that only carry the
/// serializer object around (the real dex bytecode drives the encode/decode).
// wasm: ReferenceArraySerializer / PairSerializer / TripleSerializer.
fn reference_array_serializer_init(vm: &mut Vm, args: &[JValue]) -> R {
    vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::ReferenceArraySerializer {
        class: args[1],
        child: args[2],
    });
    Ok(JValue::Null)
}

fn reference_array_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    let (class, child) = match payload(vm, args[0]) {
        Some(Native::ReferenceArraySerializer { class, child }) => (*class, *child),
        _ => return Err(npe(vm)),
    };
    let element_class = match payload(vm, class) {
        Some(Native::ClassObj(ClassOrPrim::Class(id))) => {
            vm.str_of(vm.classes[*id as usize].descriptor).to_string()
        }
        _ => "Ljava/lang/Object;".to_string(),
    };
    let list_serializer = list_serializer(vm, &[child])?;
    let list = array_list_serializer_deserialize(vm, &[list_serializer, args[1]])?;
    let items = coll_elems(vm, list)?;
    alloc_arr(vm, &element_class, items.len(), move || {
        ArrayData::Obj(items)
    })
}

const TUPLE_MEMBERS: [&str; 3] = ["first", "second", "third"];

fn tuple_serializer_init(vm: &mut Vm, args: &[JValue]) -> R {
    vm.arena.objects[args[0].as_obj() as usize].native =
        Some(Native::TupleSerializer(args[1..].to_vec()));
    Ok(JValue::Null)
}

fn tuple_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    let children = match payload(vm, args[0]) {
        Some(Native::TupleSerializer(children)) => children.clone(),
        _ => return Err(npe(vm)),
    };
    let (element, module, config) = match payload(vm, args[1]) {
        Some(Native::JsonDecoder {
            element,
            module,
            config,
            ..
        }) => (*element, *module, *config),
        _ => return Err(uoe(vm, "tuple serializers only support JSON")),
    };
    let members = object_members(vm, element);
    let mut values = Vec::with_capacity(children.len());
    for (child, name) in children.into_iter().zip(TUPLE_MEMBERS) {
        let value = match members.iter().find(|(key, _)| key == name) {
            Some((_, JsonVal::Null)) => JValue::Null,
            Some((_, value)) => {
                let node = alloc_json_node(vm, value)?;
                run_serializer(vm, child, node, module, config)?
            }
            None => return Err(decoding_err(vm, format!("Element '{name}' is missing"))),
        };
        values.push(value);
    }
    match values[..] {
        [a, b] => alloc(vm, "Lkotlin/Pair;", Native::Pair(a, b)),
        [a, b, c] => alloc(vm, "Lkotlin/Triple;", Native::Triple(a, b, c)),
        _ => Err(npe(vm)),
    }
}

fn serializer_opaque_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::Opaque);
    Ok(JValue::Null)
}

fn json_transforming_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native =
        Some(Native::JsonTransformingSerializer { inner: args[1] });
    Ok(JValue::Null)
}

fn json_transforming_inner(vm: &mut Vm, this: JValue) -> R {
    match payload(vm, this) {
        Some(Native::JsonTransformingSerializer { inner }) => Ok(*inner),
        _ => Err(npe(vm)),
    }
}

/// `JsonTransformingSerializer.deserialize(decoder)` — the subclass rewrites
/// the element, then the wrapped serializer decodes the result.
fn json_transforming_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    let inner = json_transforming_inner(vm, args[0])?;
    let (element, module, config) = match payload(vm, args[1]) {
        Some(Native::JsonDecoder {
            element,
            module,
            config,
            ..
        }) => (*element, *module, *config),
        _ => return Err(npe(vm)),
    };
    let element = inv_virt(
        vm,
        args[0],
        "transformDeserialize",
        "(Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonElement;",
        &[element],
    )?;
    run_serializer(vm, inner, element, module, config)
}

fn json_transforming_serialize(vm: &mut Vm, args: &[JValue]) -> R {
    let inner = json_transforming_inner(vm, args[0])?;
    let config = encoder_config(vm, args[1]);
    let encoded = run_serializer_encode(vm, inner, args[2], config)?;
    let node = alloc_json_node(vm, &encoded)?;
    let node = inv_virt(
        vm,
        args[0],
        "transformSerialize",
        "(Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonElement;",
        &[node],
    )?;
    let value = match payload(vm, node) {
        Some(Native::Json(value)) => value.clone(),
        _ => return Err(npe(vm)),
    };
    encoder_set_value(vm, args[1], value)
}

fn json_transforming_identity(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[1])
}

fn json_transforming_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    let inner = json_transforming_inner(vm, args[0])?;
    serializer_get_descriptor(vm, inner)
}

/// `JsonObject$Companion.serializer()` / `JsonArray$Companion.serializer()`
/// — the JsonElement serializer marker (decode/encode return the tree node).
fn json_element_serializer_marker(vm: &mut Vm, _args: &[JValue]) -> R {
    // KSerializer implements both SerializationStrategy and
    // DeserializationStrategy, matching real kotlinx objects.
    alloc(
        vm,
        "Lkotlinx/serialization/KSerializer;",
        Native::JsonElementSerializer,
    )
}

/// `JsonNames.names()` — annotation alternatives; none by default.
fn json_names_names(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc_empty_arr(vm, "Ljava/lang/String;")
}

/// `BinaryFormat.getSerializersModule()` — the module is opaque.
fn serializers_module_alloc(_vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        _vm,
        "Lkotlinx/serialization/modules/SerializersModule;",
        Native::Opaque,
    )
}

/// `Json.getSerializersModule()` — returns the module carried by Json, if any.
fn json_get_serializers_module(vm: &mut Vm, args: &[JValue]) -> R {
    let module = match payload(vm, args[0]) {
        Some(Native::JsonWithModule { module, .. }) => *module,
        _ => None,
    };
    match module {
        Some(module) => Ok(module),
        None => alloc(
            vm,
            "Lkotlinx/serialization/modules/SerializersModule;",
            Native::Opaque,
        ),
    }
}

/// `SerializersModuleBuilder.<init>()` — starts an empty registry.
fn serializers_module_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::SerializersModule { polys: Vec::new() });
    Ok(JValue::Null)
}

/// `PolymorphicModuleBuilder.<init>(base, serializer)` — opens one
/// polymorphic base registration.
fn polymorphic_module_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::SerializersModule {
        polys: vec![(args[1], Vec::new(), None)],
    });
    Ok(JValue::Null)
}

/// `PolymorphicModuleBuilder.subclass(kclass, serializer)` — registers a
/// subtype on the currently open base.
fn polymorphic_module_builder_subclass(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    let Some(Native::SerializersModule { polys }) = payload_mut(vm, JValue::Obj(this)) else {
        return Err(npe(vm));
    };
    let Some((_, subs, _)) = polys.last_mut() else {
        return Err(npe(vm));
    };
    subs.push((args[1], args[2]));
    Ok(JValue::Null)
}

/// `PolymorphicModuleBuilder.defaultDeserializer(lambda)` — fallback for
/// unknown discriminator values.
fn polymorphic_module_builder_default_deserializer(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    let Some(Native::SerializersModule { polys }) = payload_mut(vm, JValue::Obj(this)) else {
        return Err(npe(vm));
    };
    let Some((_, _, slot)) = polys.last_mut() else {
        return Err(npe(vm));
    };
    *slot = Some(args[1]);
    Ok(JValue::Null)
}

/// `PolymorphicModuleBuilder.buildTo(builder)` — merges the registration
/// into the SerializersModuleBuilder.
fn polymorphic_module_builder_build_to(vm: &mut Vm, args: &[JValue]) -> R {
    let polys = match payload(vm, args[0]) {
        Some(Native::SerializersModule { polys }) => polys.clone(),
        _ => Vec::new(),
    };
    let Some(Native::SerializersModule { polys: target }) = payload_mut(vm, args[1]) else {
        return Err(npe(vm));
    };
    target.extend(polys);
    Ok(JValue::Null)
}

/// `SerializersModuleBuilder.build()` — yields the completed module.
fn serializers_module_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let polys = match payload(vm, args[0]) {
        Some(Native::SerializersModule { polys }) => polys.clone(),
        _ => Vec::new(),
    };
    alloc(
        vm,
        "Lkotlinx/serialization/modules/SerializersModule;",
        Native::SerializersModule { polys },
    )
}

/// `SerializersModuleKt.plus(a, b)` — folds the second module into the first.
fn serializers_module_plus(vm: &mut Vm, args: &[JValue]) -> R {
    let mut polys = match payload(vm, args[0]) {
        Some(Native::SerializersModule { polys }) => polys.clone(),
        _ => Vec::new(),
    };
    if let Some(Native::SerializersModule { polys: more }) = payload(vm, args[1]) {
        polys.extend(more.clone());
    }
    alloc(
        vm,
        "Lkotlinx/serialization/modules/SerializersModule;",
        Native::SerializersModule { polys },
    )
}

/// `JsonBuilder.setSerializersModule(module)` — keeps the module on the
/// builder so `Json$default` can attach it to the resulting Json.
fn json_builder_set_serializers_module(vm: &mut Vm, args: &[JValue]) -> R {
    let module = if args[1].is_null_ref() {
        None
    } else {
        Some(args[1])
    };
    let (config, _) = builder_state(vm, args[0]);
    if let JValue::Obj(o) = args[0] {
        vm.arena.objects[o as usize].native = Some(Native::JsonWithModule { module, config });
    }
    Ok(JValue::Null)
}

/// `PolymorphicSerializer.<init>(kclass, annotations)` — remembers the base.
fn polymorphic_serializer_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::Polymorphic { base: args[1] });
    Ok(JValue::Null)
}

/// `PolymorphicSerializer.getDescriptor()` — minimal base descriptor.
fn polymorphic_get_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        Native::SerialDescriptor {
            name: "Polymorphic".into(),
            elements: Vec::new(),
            element_annotations: Vec::new(),
            optional: Vec::new(),
            kind_desc: "Lkotlinx/serialization/descriptors/StructureKind$CLASS;",
            owner: args[0],
        },
    )
}

/// Resolves a serializer object's descriptor name through the guest's
/// `getDescriptor()` (plugin generated serializers carry the serial name).
fn serializer_descriptor_name(vm: &mut Vm, serializer: JValue) -> Result<String, NatErr> {
    if !matches!(serializer, JValue::Obj(_)) {
        return Ok(String::new());
    }
    let desc = serializer_get_descriptor(vm, serializer)?;
    Ok(descriptor_name(vm, desc))
}

/// `PolymorphicSerializer.deserialize(decoder)` — reads the "type"
/// discriminator and dispatches to the subtype serializer registered in the
/// Json's SerializersModule.
fn polymorphic_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    let base = match payload(vm, args[0]) {
        Some(Native::Polymorphic { base }) => *base,
        _ => {
            return Err(nat_fatal(JvmError::Resolution(
                "polymorphic: no base class".into(),
            )))
        }
    };
    let (element, module, config) = match payload(vm, args[1]) {
        Some(Native::JsonDecoder {
            element,
            module,
            config,
            ..
        }) => (*element, *module, *config),
        _ => {
            return Err(nat_fatal(JvmError::Resolution(
                "polymorphic: no decoder".into(),
            )))
        }
    };
    let discriminator = match payload(vm, element) {
        Some(Native::Json(JsonVal::Object(entries))) => entries
            .iter()
            .find(|(k, _)| k == "type")
            .and_then(|(_, v)| match v {
                JsonVal::Str(s) => Some(s.clone()),
                _ => None,
            }),
        _ => None,
    };
    let Some(discriminator) = discriminator else {
        return Err(decoding_err(vm, "Class discriminator was missing"));
    };
    let Some(module) = module else {
        let message = format!("Serializer for subclass '{discriminator}' is not found");
        return Err(decoding_err(vm, message));
    };
    let polys = match payload(vm, module) {
        Some(Native::SerializersModule { polys }) => polys.clone(),
        _ => Vec::new(),
    };
    let mut found = None;
    let mut fallback = None;
    let mut candidates = Vec::new();
    for (poly_base, subs, default) in polys {
        if poly_base == base {
            fallback = default;
            for (kclass, serializer) in subs {
                let name = serializer_descriptor_name(vm, serializer)?;
                candidates.push(name.clone());
                if name == discriminator {
                    found = Some((kclass, serializer));
                    break;
                }
            }
        }
    }
    let serializer = if let Some((_, serializer)) = found {
        serializer
    } else {
        let Some(default) = fallback else {
            let message = format!(
                "Serializer for subclass '{discriminator}' is not found (candidates: {})",
                candidates.join(",")
            );
            return Err(decoding_err(vm, message));
        };
        let key = new_str(vm, &discriminator);
        invoke_function1(vm, default, key)?
    };
    run_serializer(vm, serializer, element, Some(module), config)
}

/// Reads a JsonBuilder's current (module, config) state.
fn builder_state(vm: &Vm, builder: JValue) -> (JsonConfig, Option<JValue>) {
    match payload(vm, builder) {
        Some(Native::JsonWithModule { module, config }) => (*config, *module),
        Some(_) => (JsonConfig::app(), None),
        None => (JsonConfig::default(), None),
    }
}

fn builder_update(vm: &mut Vm, builder: JValue, update: impl FnOnce(&mut JsonConfig)) {
    let (mut config, module) = builder_state(vm, builder);
    update(&mut config);
    if let JValue::Obj(o) = builder {
        vm.arena.objects[o as usize].native = Some(Native::JsonWithModule { module, config });
    }
}

/// `JsonBuilder.set*(...)` fallback for options we don't model yet.
fn json_builder_set(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

fn builder_set_bool(
    vm: &mut Vm,
    args: &[JValue],
    update: impl FnOnce(&mut JsonConfig, bool),
) -> R {
    let value = bool_of(vm, args[1]);
    builder_update(vm, args[0], |config| update(config, value));
    Ok(JValue::Null)
}

fn json_builder_set_ignore_unknown_keys(vm: &mut Vm, args: &[JValue]) -> R {
    builder_set_bool(vm, args, |c, v| c.ignore_unknown_keys = v)
}
fn json_builder_set_lenient(vm: &mut Vm, args: &[JValue]) -> R {
    builder_set_bool(vm, args, |c, v| c.lenient = v)
}
fn json_builder_set_encode_defaults(vm: &mut Vm, args: &[JValue]) -> R {
    builder_set_bool(vm, args, |c, v| c.encode_defaults = v)
}
fn json_builder_set_explicit_nulls(vm: &mut Vm, args: &[JValue]) -> R {
    builder_set_bool(vm, args, |c, v| c.explicit_nulls = v)
}
fn json_builder_set_allow_trailing_comma(vm: &mut Vm, args: &[JValue]) -> R {
    builder_set_bool(vm, args, |c, v| c.allow_trailing_comma = v)
}
fn json_builder_set_allow_special_floating_point_values(vm: &mut Vm, args: &[JValue]) -> R {
    builder_set_bool(vm, args, |c, v| c.allow_special_floating_point_values = v)
}
fn json_builder_set_pretty_print(vm: &mut Vm, args: &[JValue]) -> R {
    builder_set_bool(vm, args, |c, v| c.pretty_print = v)
}
fn json_builder_set_use_array_polymorphism(vm: &mut Vm, args: &[JValue]) -> R {
    builder_set_bool(vm, args, |c, v| c.use_array_polymorphism = v)
}
fn json_builder_set_coerce_input_values(vm: &mut Vm, args: &[JValue]) -> R {
    builder_set_bool(vm, args, |c, v| c.coerce_input_values = v)
}

/// `JsonKt.Json$default(json, block, mask, marker)` — runs the builder block
/// over a fresh `JsonBuilder` and returns a new Json with the captured config.
fn json_builder_default(vm: &mut Vm, args: &[JValue]) -> R {
    let base = if args[0].is_null_ref() {
        JValue::Null
    } else {
        args[0]
    };
    let (mut config, mut module) = builder_state(vm, base);
    if int_of(vm, args[2]) & 0x2 == 0 {
        let builder = alloc(
            vm,
            "Lkotlinx/serialization/json/JsonBuilder;",
            Native::JsonWithModule {
                module: None,
                config,
            },
        )?;
        invoke_function1(vm, args[1], builder)?;
        let (builder_config, builder_module) = builder_state(vm, builder);
        config = builder_config;
        if builder_module.is_some() {
            module = builder_module;
        }
    }
    alloc(
        vm,
        "Lkotlinx/serialization/json/Json;",
        Native::JsonWithModule { module, config },
    )
}

/// `JsonKt.Json(from, block)`.
fn json_builder_from(vm: &mut Vm, args: &[JValue]) -> R {
    json_builder_default(vm, &[args[0], args[1], JValue::Int(0)])
}

/// `ProtoNumber.number()` — protobuf field annotation; 0 by default.
fn proto_number_number(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(0))
}

/// `JsonClassDiscriminator.discriminator()` — kotlinx default discriminator.
fn json_class_discriminator(vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(new_str(vm, "type"))
}

/// `SerialDescriptorsKt.PrimitiveSerialDescriptor(name, kind)`.
fn primitive_serial_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0]).unwrap_or_default();
    alloc(
        vm,
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        Native::SerialDescriptor {
            name,
            elements: Vec::new(),
            element_annotations: Vec::new(),
            optional: Vec::new(),
            kind_desc: "Lkotlinx/serialization/descriptors/PrimitiveKind$STRING;",
            owner: JValue::Null,
        },
    )
}

/// `SerialDescriptorsKt.buildClassSerialDescriptor$default(...)` — element
/// configuration is driven by the generated serializer's addElement calls.
fn build_class_descriptor_default(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0]).unwrap_or_default();
    alloc(
        vm,
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        Native::SerialDescriptor {
            name,
            elements: Vec::new(),
            element_annotations: Vec::new(),
            optional: Vec::new(),
            kind_desc: "Lkotlinx/serialization/descriptors/StructureKind$CLASS;",
            owner: JValue::Null,
        },
    )
}

/// `InlineClassDescriptor.<init>(name, serializer)`.
fn inline_class_descriptor_init(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1]).unwrap_or_default();
    let owner = args.get(2).copied().unwrap_or(JValue::Null);
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::SerialDescriptor {
        name,
        elements: Vec::new(),
        element_annotations: Vec::new(),
        optional: Vec::new(),
        kind_desc: "Lkotlinx/serialization/descriptors/StructureKind$CLASS;",
        owner,
    });
    Ok(JValue::Null)
}

/// `InlineClassDescriptor.addElement(name, isInline)`.
fn inline_class_descriptor_add_element(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1]).unwrap_or_default();
    let Some(Native::SerialDescriptor { elements, .. }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    elements.push(name);
    Ok(JValue::Null)
}

/// `ArrayListSerializer.getDescriptor()`.
fn array_list_serializer_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        Native::SerialDescriptor {
            name: "kotlin.collections.ArrayList".into(),
            elements: vec!["element".into()],
            element_annotations: vec![Vec::new()],
            optional: Vec::new(),
            kind_desc: "Lkotlinx/serialization/descriptors/StructureKind$LIST;",
            owner: args[0],
        },
    )
}

/// `BuiltinSerializersKt.ListSerializer(child)`.
fn list_serializer(vm: &mut Vm, args: &[JValue]) -> R {
    let child = args[0];
    alloc(
        vm,
        "Lkotlinx/serialization/internal/ArrayListSerializer;",
        Native::ArrayListSerializer { child },
    )
}

/// `BuiltinSerializersKt.MapSerializer(k, v)`.
fn map_serializer(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/serialization/internal/LinkedHashMapSerializer;",
        Native::LinkedHashMapSerializer {
            key: args[0],
            value: args[1],
        },
    )
}

/// `BuiltinSerializersKt.serializer(StringCompanionObject)`.
fn string_serializer_of(vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(lazy_primitive_serializer(
        vm,
        "Lkotlinx/serialization/internal/StringSerializer;",
        PrimitiveSerializerKind::String,
    ))
}

/// `EnumsKt.createSimpleEnumSerializer` / `createAnnotatedEnumSerializer`.
fn enum_serializer_create(vm: &mut Vm, args: &[JValue]) -> R {
    // wasm: some callers pass fewer arguments than the annotated signature.
    let values = match args.get(1).and_then(|v| payload(vm, *v)) {
        Some(Native::Array(ArrayData::Obj(values))) => values.clone(),
        _ => Vec::new(),
    };
    let mut names = Vec::with_capacity(values.len());
    if let Some(Native::Array(ArrayData::Obj(ser_names))) = args.get(2).and_then(|v| payload(vm, *v)) {
        let ser_names = ser_names.clone();
        for (n, value) in ser_names.into_iter().zip(&values) {
            names.push(match (peek_str(vm, n), payload(vm, *value)) {
                (Some(name), _) => name.to_string(),
                (None, Some(Native::Enum { name, .. })) => name.clone(),
                _ => String::new(),
            });
        }
    }
    if names.len() != values.len() {
        for v in &values {
            let name = match payload(vm, *v) {
                Some(Native::Enum { name, .. }) => name.clone(),
                _ => String::new(),
            };
            names.push(name);
        }
    }
    alloc(
        vm,
        "Lkotlinx/serialization/internal/EnumSerializer;",
        Native::EnumSerializer { values, names },
    )
}

/// `EnumSerializer.deserialize(decoder)` — maps the JSON string value to the
/// enum constant via its serial name.
/// wasm: the `JsonElementSerializer` object instance (Kotlin `object`).
pub(crate) fn lazy_json_element_serializer(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlinx/serialization/json/JsonElementSerializer;",
        Native::Opaque,
    )
    .unwrap_or(JValue::Null)
}

/// wasm: `JsonPrimitiveSerializer` behaves like the element serializer for
/// the pass-through paths this VM supports.
pub(crate) fn lazy_json_primitive_serializer(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlinx/serialization/json/JsonPrimitiveSerializer;",
        Native::JsonElementSerializer,
    )
    .unwrap_or(JValue::Null)
}

/// wasm: `JsonElementSerializer` — pass the element through unchanged.
fn json_element_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[1]) {
        Some(Native::JsonDecoder { element, .. }) => Ok(*element),
        _ => Err(npe(vm)),
    }
}

fn json_element_serializer_serialize(vm: &mut Vm, args: &[JValue]) -> R {
    let value = args.get(1).copied().unwrap_or(JValue::Null);
    // StreamingJsonEncoder.encodeJsonElement(JsonElement)
    let _ = inv_virt(
        vm,
        args[0],
        "encodeJsonElement",
        "(Lkotlinx/serialization/json/JsonElement;)V",
        &[value],
    );
    Ok(JValue::Null)
}

/// wasm: `EnumSerializer.serialize(encoder, value)` — writes the enum's serial
/// name as a string, mirroring `deserialize`.
fn enum_serializer_serialize(vm: &mut Vm, args: &[JValue]) -> R {
    let (values, names) = match payload(vm, args[0]) {
        Some(Native::EnumSerializer { values, names }) => (values.clone(), names.clone()),
        _ => return Err(npe(vm)),
    };
    let value = args.get(2).copied().unwrap_or(JValue::Null);
    let idx = values.iter().position(|v| match (v, value) {
        (JValue::Obj(a), JValue::Obj(b)) => *a == b,
        (a, b) => *a == b,
    });
    let name = idx
        .and_then(|i| names.get(i).cloned())
        .unwrap_or_default();
    let name_obj = new_str(vm, &name);
    inv_virt(
        vm,
        args[1],
        "encodeString",
        "(Ljava/lang/String;)V",
        &[name_obj],
    )?;
    Ok(JValue::Null)
}

fn enum_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    let (values, names) = match payload(vm, args[0]) {
        Some(Native::EnumSerializer { values, names }) => (values.clone(), names.clone()),
        _ => return Err(npe(vm)),
    };
    let element = match payload(vm, args[1]) {
        Some(Native::JsonDecoder { element, .. }) => *element,
        _ => return Err(npe(vm)),
    };
    let value = match payload(vm, element) {
        Some(Native::Json(JsonVal::Str(s))) => s.clone(),
        _ => {
            return Err(decoding_err(
                vm,
                "Expected string literal for enum value",
            ))
        }
    };
    for (i, name) in names.iter().enumerate() {
        if *name == value {
            return Ok(values.get(i).copied().unwrap_or(JValue::Null));
        }
    }
    let message = format!("enum does not contain element with name '{value}'");
    Err(serialization_err(vm, message))
}

fn decode_map(
    vm: &mut Vm,
    key_ser: JValue,
    value_ser: JValue,
    element: JValue,
    module: Option<JValue>,
    config: JsonConfig,
) -> R {
    let entries = match payload(vm, element) {
        Some(Native::Json(JsonVal::Object(entries))) => entries.clone(),
        _ => return Err(decoding_err(vm, "Expected JSON object for map serializer")),
    };
    let mut out = Vec::with_capacity(entries.len());
    for (key, val) in &entries {
        let key_node = alloc_json_node(vm, &JsonVal::Str(key.clone()))?;
        let kobj = run_serializer(vm, key_ser, key_node, module, config)?;
        let node = alloc_json_node(vm, val)?;
        let v = run_serializer(vm, value_ser, node, module, config)?;
        if crate::vm::trace_enabled() {
            let vc = match v {
                JValue::Obj(o) => vm
                    .class_desc_str(vm.arena.objects[o as usize].class)
                    .rsplit('/')
                    .next()
                    .unwrap_or("?")
                    .to_string(),
                other => format!("{other:?}"),
            };
            eprintln!("DEXVM_TRACE decode_map key={key} value={vc}");
        }
        out.push((kobj, v));
    }
    alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(out))
}

fn linked_hash_map_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(o) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[o as usize].native = Some(Native::LinkedHashMapSerializer {
        key: args[1],
        value: args[2],
    });
    Ok(JValue::Null)
}

/// `LinkedHashMapSerializer.deserialize(decoder)` — decodes the decoder's
/// current JSON object into a LinkedHashMap.
fn linked_hash_map_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    let (key_ser, value_ser) = match payload(vm, args[0]) {
        Some(Native::LinkedHashMapSerializer { key, value }) => (*key, *value),
        _ => return Err(npe(vm)),
    };
    let (element, module, config) = match payload(vm, args[1]) {
        Some(Native::JsonDecoder {
            element,
            module,
            config,
            ..
        }) => (*element, *module, *config),
        _ => return Err(npe(vm)),
    };
    decode_map(vm, key_ser, value_ser, element, module, config)
}

/// `LinkedHashMapSerializer.serialize(encoder, value)` — encodes a Map into
/// the encoder's JSON object slot.
// wasm:
fn linked_hash_map_serialize(vm: &mut Vm, args: &[JValue]) -> R {
    let config = encoder_config(vm, args[1]);
    let encoded = run_serializer_encode(vm, args[0], args[2], config)?;
    encoder_set_value(vm, args[1], encoded)
}

fn linked_hash_map_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        Native::SerialDescriptor {
            name: "LinkedHashMap".into(),
            elements: vec!["key".into(), "value".into()],
            element_annotations: vec![Vec::new(), Vec::new()],
            optional: Vec::new(),
            kind_desc: "Lkotlinx/serialization/descriptors/StructureKind$MAP;",
            owner: args[0],
        },
    )
}

/// Direct `deserialize(Decoder)` call on primitive serializers
/// (StringSerializer, IntSerializer, LongSerializer).
fn primitive_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::PrimitiveSerializer(kind)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    let kind = *kind;
    let json_input = match payload(vm, args[1]) {
        Some(Native::JsonDecoder {
            element, config, ..
        }) => Some((*element, *config)),
        _ => None,
    };
    if let Some((element, config)) = json_input {
        let value = match payload(vm, element) {
            Some(Native::Json(value)) => value.clone(),
            _ => JsonVal::Null,
        };
        return primitive_decode_boxed(vm, args[0], kind, &value, config.lenient);
    }
    // wasm: generic kotlinx.serialization Decoder path (e.g. bundled ProtoBuf AbstractDecoder).
    let JValue::Obj(dec_obj) = args[1] else {
        return Err(npe(vm));
    };
    let is_bool = match args[0] {
        JValue::Obj(id) => vm
            .str_of(vm.classes[vm.arena.objects[id as usize].class as usize].descriptor)
            .contains("BooleanSerializer"),
        _ => false,
    };
    let (mname, msig) = match kind {
        PrimitiveSerializerKind::String | PrimitiveSerializerKind::Instant => {
            ("decodeString", "()Ljava/lang/String;")
        }
        PrimitiveSerializerKind::Int if is_bool => ("decodeBoolean", "()Z"),
        PrimitiveSerializerKind::Int => ("decodeInt", "()I"),
        PrimitiveSerializerKind::Long => ("decodeLong", "()J"),
        PrimitiveSerializerKind::Float => ("decodeFloat", "()F"),
        PrimitiveSerializerKind::Double => ("decodeDouble", "()D"),
    };
    let mref = MethodRef {
        name: vm.intern(mname),
        sig: vm.intern(msig),
        ret: 0,
        args: Vec::new(),
        class_desc: 0,
    };
    let t = vm
        .resolve_target(InvokeKind::Interface, &mref, Some(dec_obj), 0)
        .map_err(nat_fatal)?;
    let raw = vm.call_target(t, vec![args[1]]).map_err(nat_fatal)?;
    match kind {
        PrimitiveSerializerKind::String => Ok(raw),
        PrimitiveSerializerKind::Instant => {
            let text = jstr(vm, raw)?;
            decode_instant(vm, &text)
        }
        PrimitiveSerializerKind::Int if is_bool => {
            alloc(vm, "Ljava/lang/Boolean;", Native::BoolBox(int_of(vm, raw) != 0))
        }
        PrimitiveSerializerKind::Int => {
            alloc(vm, "Ljava/lang/Integer;", Native::IntBox(int_of(vm, raw)))
        }
        PrimitiveSerializerKind::Long => {
            alloc(vm, "Ljava/lang/Long;", Native::LongBox(long_of(vm, raw)))
        }
        PrimitiveSerializerKind::Float => {
            alloc(vm, "Ljava/lang/Float;", Native::FloatBox(float_of(vm, raw)))
        }
        PrimitiveSerializerKind::Double => {
            alloc(vm, "Ljava/lang/Double;", Native::DoubleBox(double_of(vm, raw)))
        }
    }
}

/// `EnumSerializer.getDescriptor()` — the enum serial name.
fn enum_serializer_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    let (names, _) = match payload(vm, args[0]) {
        Some(Native::EnumSerializer { values, names }) => (names.clone(), values),
        _ => return Err(npe(vm)),
    };
    alloc(
        vm,
        "Lkotlinx/serialization/internal/EnumDescriptor;",
        Native::SerialDescriptor {
            name: String::new(),
            elements: names,
            element_annotations: Vec::new(),
            optional: Vec::new(),
            kind_desc: "Lkotlinx/serialization/descriptors/SerialKind$ENUM;",
            owner: args[0],
        },
    )
}

/// Invokes a `Function1` with one argument (unit lambdas like
/// `JsonObjectBuilder.() -> Unit` compile to Function1).
fn invoke_function1(vm: &mut Vm, f: JValue, arg: JValue) -> R {
    if f.is_null_ref() {
        return Ok(JValue::Null);
    }
    inv_virt(
        vm,
        f,
        "invoke",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        &[arg],
    )
}

/// `JsonArrayBuilder.<init>()`.
fn json_array_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::Json(JsonVal::Array(Vec::new())));
    Ok(JValue::Null)
}

/// `JsonArrayBuilder.add(element)Z` — appends and always returns true.
fn json_array_builder_add(vm: &mut Vm, args: &[JValue]) -> R {
    let element = match payload(vm, args[1]) {
        Some(Native::Json(value)) => value.clone(),
        _ => return Err(iae(vm, "JsonArrayBuilder value is not a JsonElement")),
    };
    match payload_mut(vm, args[0]) {
        Some(Native::Json(JsonVal::Array(values))) => values.push(element),
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Int(1))
}

/// `JsonArrayBuilder.build()`.
fn json_array_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let array = match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Array(values))) => JsonVal::Array(values.clone()),
        _ => return Err(npe(vm)),
    };
    alloc_json_node(vm, &array)
}

/// `JsonElementBuildersKt.add(builder, String)Z`.
fn json_array_add_string(vm: &mut Vm, args: &[JValue]) -> R {
    let value = json_string_or_null(vm, args[1])?;
    let node = alloc_json_node(vm, &value)?;
    json_array_builder_add(vm, &[args[0], node])?;
    Ok(JValue::Int(1))
}

/// `JsonElementBuildersKt.addAllStrings(builder, collection)Z`.
fn json_array_add_all_strings(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[1])?;
    for item in items {
        let value = json_string_or_null(vm, item)?;
        let node = alloc_json_node(vm, &value)?;
        json_array_builder_add(vm, &[args[0], node])?;
    }
    Ok(JValue::Int(1))
}

/// `JsonElementBuildersKt.addJsonObject(builder, block)Z`.
fn json_array_add_json_object(vm: &mut Vm, args: &[JValue]) -> R {
    let builder = alloc(
        vm,
        "Lkotlinx/serialization/json/JsonObjectBuilder;",
        Native::Json(JsonVal::Object(Vec::new())),
    )?;
    invoke_function1(vm, args[1], builder)?;
    let object = json_object_builder_build(vm, &[builder])?;
    json_array_builder_add(vm, &[args[0], object])?;
    Ok(JValue::Int(1))
}

/// `JsonElementBuildersKt.putJsonObject(builder, key, block)`.
fn json_builder_put_json_object(vm: &mut Vm, args: &[JValue]) -> R {
    let builder = alloc(
        vm,
        "Lkotlinx/serialization/json/JsonObjectBuilder;",
        Native::Json(JsonVal::Object(Vec::new())),
    )?;
    invoke_function1(vm, args[2], builder)?;
    let object = json_object_builder_build(vm, &[builder])?;
    json_object_builder_put(vm, &[args[0], args[1], object])?;
    Ok(object)
}

/// `JsonElementBuildersKt.putJsonArray(builder, key, block)`.
fn json_builder_put_json_array(vm: &mut Vm, args: &[JValue]) -> R {
    let builder = alloc(
        vm,
        "Lkotlinx/serialization/json/JsonArrayBuilder;",
        Native::Json(JsonVal::Array(Vec::new())),
    )?;
    invoke_function1(vm, args[2], builder)?;
    let array = json_array_builder_build(vm, &[builder])?;
    json_object_builder_put(vm, &[args[0], args[1], array])?;
    Ok(array)
}

/// `JsonElementBuildersKt.put(builder, key, Boolean)`.
fn json_builder_put_bool(vm: &mut Vm, args: &[JValue]) -> R {
    let value = if args[2].is_null_ref() {
        JsonVal::Null
    } else {
        JsonVal::Bool(bool_of(vm, args[2]))
    };
    let element = alloc_json_node(vm, &value)?;
    json_object_builder_put(vm, &[args[0], args[1], element])?;
    Ok(element)
}

/// `JsonElementBuildersKt.put(builder, key, null)`.
fn json_builder_put_null(vm: &mut Vm, args: &[JValue]) -> R {
    let element = alloc_json_node(vm, &JsonVal::Null)?;
    json_object_builder_put(vm, &[args[0], args[1], element])?;
    Ok(element)
}

/// `BinaryFormat.decodeFromByteArray(strategy, bytes)`.
fn binary_format_decode_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[2]).ok_or_else(|| npe(vm))?;
    let text = String::from_utf8_lossy(&bytes);
    let config = json_config_of(vm, args[0]);
    let val = parse_json_with(&text, config.lenient, config.allow_trailing_comma)
        .map_err(|e| decoding_err(vm, format!("json: {e}")))?;
    let node = alloc_json_node(vm, &val)?;
    run_serializer(vm, args[1], node, None, config)
}

/// `BinaryFormat.encodeToByteArray(strategy, value)`.
fn binary_format_encode_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let config = json_config_of(vm, args[0]);
    let value = run_serializer_encode(vm, args[1], args[2], config)?;
    let text = jsonval_to_json(&value);
    let data = text
        .into_bytes()
        .into_iter()
        .map(|b| b as i8)
        .collect::<Vec<_>>();
    alloc_arr(vm, "B", data.len(), move || ArrayData::Byte(data))
}

/// `JvmStreamsKt.decodeFromStream(json, strategy, stream)` — reads the
/// ByteArrayInputStream payload to the end and decodes it.
fn jvm_streams_decode(vm: &mut Vm, args: &[JValue]) -> R {
    let (bytes, pos) = match payload(vm, args[2]) {
        Some(Native::ByteArrayInputStream { bytes, pos }) => (bytes.clone(), *pos),
        _ => return Err(npe(vm)),
    };
    let text = String::from_utf8_lossy(&bytes[pos..]);
    let config = json_config_of(vm, args[0]);
    let val = parse_json_with(&text, config.lenient, config.allow_trailing_comma)
        .map_err(|e| decoding_err(vm, format!("json: {e}")))?;
    let module = json_module_of(vm, args[0]);
    let node = alloc_json_node(vm, &val)?;
    run_serializer(vm, args[1], node, module, config)
}

// ---------------------------------------------------------------------------
// JsonObject / JsonArray collection surface
// ---------------------------------------------------------------------------

/// `JsonObject.size()`.
fn json_object_size(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => Ok(JValue::Int(entries.len() as i32)),
        _ => Err(npe(vm)),
    }
}

/// `JsonObject.isEmpty()`.
fn json_object_is_empty(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => {
            Ok(JValue::Int(i32::from(entries.is_empty())))
        }
        _ => Err(npe(vm)),
    }
}

/// `JsonArray.isEmpty()`.
fn json_array_is_empty(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Array(values))) => Ok(JValue::Int(i32::from(values.is_empty()))),
        _ => Err(npe(vm)),
    }
}

/// `JsonObject.entrySet()` — a Set of Map.Entry backed by a HashMap.
fn json_object_key_set(vm: &mut Vm, args: &[JValue]) -> R {
    let keys: Vec<String> = match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => {
            entries.iter().map(|(k, _)| k.clone()).collect()
        }
        _ => return Err(npe(vm)),
    };
    let keys = keys.iter().map(|k| new_str(vm, k)).collect();
    alloc(vm, "Ljava/util/LinkedHashSet;", Native::Set(keys))
}

fn json_object_entry_set(vm: &mut Vm, args: &[JValue]) -> R {
    let entries = match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => entries.clone(),
        _ => return Err(npe(vm)),
    };
    let mut map_entries = Vec::with_capacity(entries.len());
    for (key, value) in entries {
        map_entries.push((new_str(vm, &key), alloc_json_node(vm, &value)?));
    }
    let map = alloc(vm, "Ljava/util/HashMap;", Native::Map(map_entries.clone()))?;
    let JValue::Obj(mid) = map else {
        return Err(npe(vm));
    };
    let mut items = Vec::with_capacity(map_entries.len());
    for idx in 0..map_entries.len() {
        items.push(entry_alloc(vm, mid, idx)?);
    }
    alloc(vm, "Ljava/util/HashSet;", Native::Set(items))
}

// ---------------------------------------------------------------------------
// JsonPrimitive accessors
// ---------------------------------------------------------------------------

fn json_primitive_value(vm: &mut Vm, args: &[JValue]) -> Result<JsonVal, NatErr> {
    match payload(vm, args[0]) {
        Some(Native::Json(value)) => Ok(value.clone()),
        _ => Err(npe(vm)),
    }
}

/// `JsonElementKt.getInt(primitive)`.
fn json_primitive_int(vm: &mut Vm, args: &[JValue]) -> R {
    let v = json_primitive_value(vm, args)?;
    match json_number_to_i32(&v, true) {
        Some(n) => Ok(JValue::Int(n)),
        None => Err(nfe(vm, format!("{} is not a valid Int", summary_of(&v)))),
    }
}

/// `JsonElementKt.getIntOrNull(primitive)`.
fn json_primitive_int_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let v = json_primitive_value(vm, args)?;
    match json_number_to_i32(&v, true) {
        Some(n) => boxed(vm, "Ljava/lang/Integer;", Native::IntBox(n)),
        None => Ok(JValue::Null),
    }
}

/// `JsonElementKt.getLong(primitive)`.
fn json_primitive_long(vm: &mut Vm, args: &[JValue]) -> R {
    let v = json_primitive_value(vm, args)?;
    match json_number_to_i64(&v, true) {
        Some(n) => Ok(JValue::Long(n)),
        None => Err(nfe(vm, format!("{} is not a valid Long", summary_of(&v)))),
    }
}

/// `JsonElementKt.getLongOrNull(primitive)`.
fn json_primitive_long_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let v = json_primitive_value(vm, args)?;
    match json_number_to_i64(&v, true) {
        Some(n) => boxed(vm, "Ljava/lang/Long;", Native::LongBox(n)),
        None => Ok(JValue::Null),
    }
}

/// `JsonElementKt.getFloat(primitive)`.
fn json_primitive_float(vm: &mut Vm, args: &[JValue]) -> R {
    let v = json_primitive_value(vm, args)?;
    match json_number_to_f32(&v, true) {
        Some(n) => Ok(JValue::Float(n)),
        None => Err(nfe(vm, format!("{} is not a valid Float", summary_of(&v)))),
    }
}

/// `JsonElementKt.getFloatOrNull(primitive)`.
fn json_primitive_float_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let v = json_primitive_value(vm, args)?;
    match json_number_to_f32(&v, true) {
        Some(n) => boxed(vm, "Ljava/lang/Float;", Native::FloatBox(n)),
        None => Ok(JValue::Null),
    }
}

/// `JsonElementKt.getDouble(primitive)`.
fn json_primitive_double(vm: &mut Vm, args: &[JValue]) -> R {
    let v = json_primitive_value(vm, args)?;
    match json_number_to_f64(&v, true) {
        Some(n) => Ok(JValue::Double(n)),
        None => Err(nfe(vm, format!("{} is not a valid Double", summary_of(&v)))),
    }
}

/// `JsonElementKt.getDoubleOrNull(primitive)`.
fn json_primitive_double_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let v = json_primitive_value(vm, args)?;
    match json_number_to_f64(&v, true) {
        Some(n) => boxed(vm, "Ljava/lang/Double;", Native::DoubleBox(n)),
        None => Ok(JValue::Null),
    }
}

/// `JsonElementKt.getBoolean(primitive)`.
fn json_primitive_bool(vm: &mut Vm, args: &[JValue]) -> R {
    let v = json_primitive_value(vm, args)?;
    match json_bool_value(&v, true) {
        Some(b) => Ok(JValue::Int(i32::from(b))),
        None => Err(nfe(vm, format!("{} is not a valid Boolean", summary_of(&v)))),
    }
}

/// `JsonElementKt.getBooleanOrNull(primitive)`.
fn json_primitive_bool_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let v = json_primitive_value(vm, args)?;
    match json_bool_value(&v, true) {
        Some(b) => boxed(vm, "Ljava/lang/Boolean;", Native::BoolBox(b)),
        None => Ok(JValue::Null),
    }
}

/// `JsonElementKt.JsonPrimitive(Boolean)`.
fn json_primitive_of_bool(vm: &mut Vm, args: &[JValue]) -> R {
    alloc_json_node(vm, &JsonVal::Bool(bool_of(vm, args[0])))
}

/// `JsonElementKt.JsonPrimitive(Number)`.
fn json_primitive_of_number(vm: &mut Vm, args: &[JValue]) -> R {
    let text = to_string_of(vm, args[0])?;
    let value = text
        .parse::<i64>()
        .map(JsonVal::Int)
        .unwrap_or_else(|_| JsonVal::Double(text.parse().unwrap_or(0.0)));
    alloc_json_node(vm, &value)
}

// ---------------------------------------------------------------------------
// natives table
// ---------------------------------------------------------------------------

pub(crate) const SERIALIZATION_TABLE: &[NativeEntry] = &[
    ne!(
        "Lkotlinx/serialization/json/Json;",
        "parseToJsonElement",
        "(Ljava/lang/String;)Lkotlinx/serialization/json/JsonElement;",
        true,
        json_parse_to_element
    ),
    ne!(
        "Lkotlinx/serialization/json/Json;",
        "getSerializersModule",
        "()Lkotlinx/serialization/modules/SerializersModule;",
        true,
        json_get_serializers_module
    ),
    ne!(
        "Lkotlinx/serialization/json/JsonPrimitive;",
        "getContent",
        "()Ljava/lang/String;",
        true,
        json_primitive_content
    ),
    ne!(
        "Lkotlinx/serialization/json/JsonElementKt;",
        "getJsonPrimitive",
        "(Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonPrimitive;",
        false,
        json_element_get_primitive
    ),
    ne!(
        "Lkotlinx/serialization/json/JsonElementKt;",
        "getJsonArray",
        "(Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonArray;",
        false,
        json_element_get_array
    ),
    ne!(
        "Lkotlinx/serialization/json/JsonElementKt;",
        "getJsonObject",
        "(Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonObject;",
        false,
        json_element_get_object
    ),
    ne!(
        "Lkotlinx/serialization/json/JsonObject;",
        "get",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        json_object_get
    ),
    ne!("Lkotlinx/serialization/json/JsonObject;", "<init>", "(Ljava/util/Map;)V", true, json_object_init),
    ne!("Lkotlinx/serialization/json/JsonObject;", "containsKey", "(Ljava/lang/Object;)Z", true, json_object_contains_key),
    ne!("Lkotlinx/serialization/json/JsonObjectBuilder;", "<init>", "()V", true, json_object_builder_init),
    ne!("Lkotlinx/serialization/json/JsonObjectBuilder;", "build", "()Lkotlinx/serialization/json/JsonObject;", true, json_object_builder_build),
    ne!("Lkotlinx/serialization/json/JsonObjectBuilder;", "put", "(Ljava/lang/String;Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonElement;", true, json_object_builder_put),
    ne!("Lkotlinx/serialization/json/JsonElementBuildersKt;", "put", "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Ljava/lang/String;)Lkotlinx/serialization/json/JsonElement;", false, json_builder_put_string),
    ne!("Lkotlinx/serialization/json/JsonElementBuildersKt;", "put", "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Ljava/lang/Number;)Lkotlinx/serialization/json/JsonElement;", false, json_builder_put_number),
    ne!("Lkotlinx/serialization/json/JsonElementKt;", "JsonPrimitive", "(Ljava/lang/String;)Lkotlinx/serialization/json/JsonPrimitive;", false, json_primitive_string),
    ne!("Lkotlinx/serialization/json/JsonElementKt;", "getContentOrNull", "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/String;", false, json_content_or_null),
    ne!("Lkotlinx/serialization/json/JsonPrimitive;", "isString", "()Z", true, json_primitive_is_string),
    ne!("Lkotlinx/serialization/json/JsonObject;", "keySet", "()Ljava/util/Set;", true, json_object_key_set),
    ne!("Lkotlinx/serialization/json/JsonArray;", "<init>", "(Ljava/util/List;)V", true, json_array_init),
    ne!("Lkotlinx/serialization/json/JsonArray;", "get", "(I)Lkotlinx/serialization/json/JsonElement;", true, json_array_get),
    ne!("Lkotlinx/serialization/json/JsonArray;", "get", "(I)Ljava/lang/Object;", true, json_array_get),
    ne!("Lkotlinx/serialization/json/JsonArray;", "size", "()I", true, json_array_size),
    ne!("Lkotlinx/serialization/json/JsonArray;", "iterator", "()Ljava/util/Iterator;", true, json_array_iterator),
    ne!("Lkotlinx/serialization/json/JsonObject;", "values", "()Ljava/util/Collection;", true, json_object_values),
    ne!(
        "Lkotlinx/serialization/json/Json;",
        "decodeFromJsonElement",
        "(Lkotlinx/serialization/DeserializationStrategy;Lkotlinx/serialization/json/JsonElement;)Ljava/lang/Object;",
        true,
        json_decode_from_json_element
    ),
    ne!(
        "Lkotlinx/serialization/json/Json;",
        "decodeFromString",
        "(Lkotlinx/serialization/DeserializationStrategy;Ljava/lang/String;)Ljava/lang/Object;",
        true,
        json_decode_from_string
    ),
    ne!(
        "Lkotlinx/serialization/json/Json;",
        "encodeToString",
        "(Lkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)Ljava/lang/String;",
        true,
        json_encode_to_string
    ),
    ne!(
        "Lkotlinx/serialization/json/Json;",
        "encodeToJsonElement",
        "(Lkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)Lkotlinx/serialization/json/JsonElement;",
        true,
        json_encode_to_json_element
    ),
    ne!(
        "Lkotlinx/serialization/json/JsonElement$Companion;",
        "serializer",
        "()Lkotlinx/serialization/KSerializer;",
        true,
        json_element_companion_serializer
    ),
    ne!(
        "Lkotlinx/serialization/json/okio/OkioStreamsKt;",
        "decodeFromBufferedSource",
        "(Lkotlinx/serialization/json/Json;Lkotlinx/serialization/DeserializationStrategy;Lokio/BufferedSource;)Ljava/lang/Object;",
        false,
        okio_decode_from_buffered_source
    ),
    ne!(
        "Lkotlinx/serialization/json/okio/OkioStreamsKt;",
        "encodeToBufferedSink",
        "(Lkotlinx/serialization/json/Json;Lkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;Lokio/BufferedSink;)V",
        false,
        okio_encode_to_buffered_sink
    ),
    ne!(
        "Lkotlinx/serialization/builtins/BuiltinSerializersKt;",
        "getNullable",
        "(Lkotlinx/serialization/KSerializer;)Lkotlinx/serialization/KSerializer;",
        false,
        builtin_get_nullable
    ),
    ne!(
        "Lkotlinx/serialization/internal/NullableSerializer;",
        "getDescriptor",
        "()Lkotlinx/serialization/descriptors/SerialDescriptor;",
        true,
        nullable_serializer_descriptor
    ),
    ne!(
        "Lkotlinx/serialization/internal/NullableSerializer;",
        "serialize",
        "(Lkotlinx/serialization/encoding/Encoder;Ljava/lang/Object;)V",
        true,
        nullable_serializer_serialize
    ),
    ne!(
        "Lkotlinx/serialization/internal/NullableSerializer;",
        "deserialize",
        "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;",
        true,
        nullable_serializer_deserialize
    ),
    ne!(
        "Lkotlinx/serialization/internal/PluginExceptionsKt;",
        "throwMissingFieldException",
        "(IILkotlinx/serialization/descriptors/SerialDescriptor;)V",
        false,
        throw_missing_field
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "beginStructure",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/CompositeEncoder;",
        true,
        enc_begin_structure
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "encodeStringElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILjava/lang/String;)V",
        true,
        enc_encode_string_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "encodeIntElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;II)V",
        true,
        enc_encode_int_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "encodeLongElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;IJ)V",
        true,
        enc_encode_long_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "encodeBooleanElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;IZ)V",
        true,
        enc_encode_bool_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "encodeFloatElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;IF)V",
        true,
        enc_encode_float_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "encodeDoubleElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;ID)V",
        true,
        enc_encode_double_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "encodeSerializableElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)V",
        true,
        enc_encode_serializable_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "encodeNullableSerializableElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)V",
        true,
        enc_encode_nullable_serializable_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "shouldEncodeElementDefault",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Z",
        true,
        enc_should_encode_element_default
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "endStructure",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;)V",
        true,
        enc_end_structure
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "encodeString",
        "(Ljava/lang/String;)V",
        true,
        enc_encode_string
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "encodeInt",
        "(I)V",
        true,
        enc_encode_int
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "encodeLong",
        "(J)V",
        true,
        enc_encode_long
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "encodeBoolean",
        "(Z)V",
        true,
        enc_encode_bool
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "encodeFloat",
        "(F)V",
        true,
        enc_encode_float
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        "encodeDouble",
        "(D)V",
        true,
        enc_encode_double
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "beginStructure",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/CompositeDecoder;",
        true,
        dec_begin_structure
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "decodeSequentially",
        "()Z",
        true,
        dec_decode_sequentially
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "decodeElementIndex",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;)I",
        true,
        dec_decode_element_index
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "decodeStringElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Ljava/lang/String;",
        true,
        dec_decode_string_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "decodeIntElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)I",
        true,
        dec_decode_int_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "decodeLongElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)J",
        true,
        dec_decode_long_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "decodeFloatElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)F",
        true,
        dec_decode_float_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "decodeDoubleElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)D",
        true,
        dec_decode_double_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "decodeBooleanElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Z",
        true,
        dec_decode_bool_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "decodeCollectionSize",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;)I",
        true,
        dec_decode_collection_size
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "decodeSerializableElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        dec_decode_serializable_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "decodeNullableSerializableElement",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        dec_decode_nullable_serializable_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "endStructure",
        "(Lkotlinx/serialization/descriptors/SerialDescriptor;)V",
        true,
        dec_end_structure
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "decodeJsonElement",
        "()Lkotlinx/serialization/json/JsonElement;",
        true,
        dec_decode_json_element
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "decodeString",
        "()Ljava/lang/String;",
        true,
        dec_decode_string
    ),
    ne!(
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        "decodeInt",
        "()I",
        true,
        dec_decode_int
    ),
    ne!(
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        "<init>",
        "(Ljava/lang/String;Lkotlinx/serialization/internal/GeneratedSerializer;I)V",
        true,
        descriptor_init
    ),
    ne!(
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        "addElement",
        "(Ljava/lang/String;Z)V",
        true,
        descriptor_add_element
    ),
    ne!(
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        "getElementName",
        "(I)Ljava/lang/String;",
        true,
        descriptor_get_element_name
    ),
    ne!(
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        "getElementsCount",
        "()I",
        true,
        descriptor_get_elements_count
    ),
    ne!(
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        "getSerialName",
        "()Ljava/lang/String;",
        true,
        descriptor_get_serial_name
    ),
    ne!("Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;", "pushAnnotation", "(Ljava/lang/annotation/Annotation;)V", true, descriptor_push_annotation),
    // wasm: SerialDescriptor.getKind() and metadata queries for ProtoBuf/custom decoders.
    ne!("Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;", "getKind", "()Lkotlinx/serialization/descriptors/SerialKind;", true, descriptor_get_kind),
    ne!("Lkotlinx/serialization/descriptors/SerialDescriptor;", "getKind", "()Lkotlinx/serialization/descriptors/SerialKind;", true, descriptor_get_kind),
    ne!("Lkotlinx/serialization/internal/EnumDescriptor;", "getKind", "()Lkotlinx/serialization/descriptors/SerialKind;", true, enum_descriptor_get_kind),
    ne!("Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;", "getElementAnnotations", "(I)Ljava/util/List;", true, descriptor_get_element_annotations),
    ne!("Lkotlinx/serialization/descriptors/SerialDescriptor;", "getElementAnnotations", "(I)Ljava/util/List;", true, descriptor_get_element_annotations),
    ne!("Lkotlinx/serialization/internal/EnumDescriptor;", "getElementAnnotations", "(I)Ljava/util/List;", true, descriptor_get_element_annotations),
    ne!("Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;", "getAnnotations", "()Ljava/util/List;", true, descriptor_get_annotations),
    ne!("Lkotlinx/serialization/descriptors/SerialDescriptor;", "getAnnotations", "()Ljava/util/List;", true, descriptor_get_annotations),
    ne!("Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;", "getElementIndex", "(Ljava/lang/String;)I", true, descriptor_get_element_index),
    ne!("Lkotlinx/serialization/descriptors/SerialDescriptor;", "getElementIndex", "(Ljava/lang/String;)I", true, descriptor_get_element_index),
    ne!("Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;", "isElementOptional", "(I)Z", true, descriptor_is_element_optional),
    ne!("Lkotlinx/serialization/descriptors/SerialDescriptor;", "isElementOptional", "(I)Z", true, descriptor_is_element_optional),
    ne!("Lkotlinx/serialization/json/JsonObject;", "toString", "()Ljava/lang/String;", true, json_node_to_string),
    ne!("Lkotlinx/serialization/json/JsonObject;", "equals", "(Ljava/lang/Object;)Z", true, json_node_equals),
    ne!("Lkotlinx/serialization/json/JsonObject;", "hashCode", "()I", true, json_node_hash_code),
    ne!("Lkotlinx/serialization/json/JsonArray;", "toString", "()Ljava/lang/String;", true, json_node_to_string),
    ne!("Lkotlinx/serialization/json/JsonArray;", "equals", "(Ljava/lang/Object;)Z", true, json_node_equals),
    ne!("Lkotlinx/serialization/json/JsonArray;", "hashCode", "()I", true, json_node_hash_code),
    ne!("Lkotlinx/serialization/json/JsonPrimitive;", "toString", "()Ljava/lang/String;", true, json_node_to_string),
    ne!("Lkotlinx/serialization/json/JsonPrimitive;", "equals", "(Ljava/lang/Object;)Z", true, json_node_equals),
    ne!("Lkotlinx/serialization/json/JsonPrimitive;", "hashCode", "()I", true, json_node_hash_code),
    ne!("Lkotlinx/serialization/json/JsonPrimitive;", "toString", "()Ljava/lang/String;", true, json_node_to_string),
    ne!("Lkotlinx/serialization/json/JsonNull;", "toString", "()Ljava/lang/String;", true, json_node_to_string),
    ne!("Lkotlinx/serialization/json/JsonNull;", "equals", "(Ljava/lang/Object;)Z", true, json_node_equals),
    ne!("Lkotlinx/serialization/json/JsonNull;", "hashCode", "()I", true, json_node_hash_code),
    ne!("Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;", "isNullable", "()Z", true, descriptor_is_nullable),
    ne!("Lkotlinx/serialization/descriptors/SerialDescriptor;", "isNullable", "()Z", true, descriptor_is_nullable),
    ne!("Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;", "isInline", "()Z", true, descriptor_false),
    ne!("Lkotlinx/serialization/descriptors/SerialDescriptor;", "isInline", "()Z", true, descriptor_false),
    ne!("Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;", "getElementDescriptor", "(I)Lkotlinx/serialization/descriptors/SerialDescriptor;", true, descriptor_get_element_descriptor),
    ne!("Lkotlinx/serialization/descriptors/SerialDescriptor;", "getElementDescriptor", "(I)Lkotlinx/serialization/descriptors/SerialDescriptor;", true, descriptor_get_element_descriptor),
    ne!("Lkotlinx/serialization/internal/StringSerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, primitive_serializer_descriptor),
    ne!("Lkotlinx/serialization/internal/IntSerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, primitive_serializer_descriptor),
    ne!("Lkotlinx/serialization/internal/InstantSerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, primitive_serializer_descriptor),
    ne!("Lkotlinx/serialization/internal/InstantSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, primitive_serializer_deserialize),
    ne!("Lkotlinx/serialization/internal/LongSerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, primitive_serializer_descriptor),
    ne!("Lkotlinx/serialization/internal/BooleanSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, primitive_serializer_deserialize),
    ne!("Lkotlinx/serialization/internal/BooleanSerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, primitive_serializer_descriptor),
    ne!("Lkotlinx/serialization/internal/FloatSerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, primitive_serializer_descriptor),
    ne!("Lkotlinx/serialization/internal/DoubleSerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, primitive_serializer_descriptor),
    ne!(
        "Lkotlinx/serialization/internal/ArrayListSerializer;",
        "<init>",
        "(Lkotlinx/serialization/KSerializer;)V",
        true,
        array_list_serializer_init
    ),
    ne!(
        "Lkotlinx/serialization/internal/ArrayListSerializer;",
        "deserialize",
        "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;",
        true,
        array_list_serializer_deserialize
    ),
    ne!(
        "Lkotlinx/serialization/UnknownFieldException;",
        "<init>",
        "(I)V",
        true,
        descriptor_init_placeholder
    ),
    ne!("Lkotlinx/serialization/internal/LinkedHashMapSerializer;", "<init>", "(Lkotlinx/serialization/KSerializer;Lkotlinx/serialization/KSerializer;)V", true, linked_hash_map_init),
    ne!("Lkotlinx/serialization/internal/LinkedHashMapSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, linked_hash_map_deserialize),
    ne!("Lkotlinx/serialization/internal/LinkedHashMapSerializer;", "serialize", "(Lkotlinx/serialization/encoding/Encoder;Ljava/lang/Object;)V", true, linked_hash_map_serialize),
    ne!("Lkotlinx/serialization/internal/StringSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, primitive_serializer_deserialize),
    ne!("Lkotlinx/serialization/internal/IntSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, primitive_serializer_deserialize),
    ne!("Lkotlinx/serialization/internal/LongSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, primitive_serializer_deserialize),
    ne!("Lkotlinx/serialization/internal/FloatSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, primitive_serializer_deserialize),
    ne!("Lkotlinx/serialization/internal/DoubleSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, primitive_serializer_deserialize),
    ne!("Lkotlinx/serialization/internal/LinkedHashMapSerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, linked_hash_map_descriptor),
    ne!("Lkotlinx/serialization/json/JsonObject$Companion;", "serializer", "()Lkotlinx/serialization/KSerializer;", true, json_element_serializer_marker),
    ne!("Lkotlinx/serialization/json/JsonPrimitive$Companion;", "serializer", "()Lkotlinx/serialization/KSerializer;", true, json_element_serializer_marker),
    ne!("Lkotlinx/serialization/json/JsonArray$Companion;", "serializer", "()Lkotlinx/serialization/KSerializer;", true, json_element_serializer_marker),
    ne!("Lkotlinx/serialization/json/JsonNames;", "names", "()[Ljava/lang/String;", true, json_names_names),
    ne!("Lkotlinx/serialization/BinaryFormat;", "getSerializersModule", "()Lkotlinx/serialization/modules/SerializersModule;", true, serializers_module_alloc),
    ne!("Lkotlinx/serialization/BinaryFormat;", "decodeFromByteArray", "(Lkotlinx/serialization/DeserializationStrategy;[B)Ljava/lang/Object;", true, binary_format_decode_bytes),
    ne!("Lkotlinx/serialization/BinaryFormat;", "encodeToByteArray", "(Lkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)[B", true, binary_format_encode_bytes),
    ne!("Lkotlinx/serialization/json/JsonTransformingSerializer;", "<init>", "(Lkotlinx/serialization/KSerializer;)V", true, json_transforming_init),
    ne!("Lkotlinx/serialization/json/JsonTransformingSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, json_transforming_deserialize),
    ne!("Lkotlinx/serialization/json/JsonTransformingSerializer;", "serialize", "(Lkotlinx/serialization/encoding/Encoder;Ljava/lang/Object;)V", true, json_transforming_serialize),
    ne!("Lkotlinx/serialization/json/JsonTransformingSerializer;", "transformDeserialize", "(Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonElement;", true, json_transforming_identity),
    ne!("Lkotlinx/serialization/json/JsonTransformingSerializer;", "transformSerialize", "(Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonElement;", true, json_transforming_identity),
    ne!("Lkotlinx/serialization/json/JsonTransformingSerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, json_transforming_descriptor),
    ne!("Lkotlinx/serialization/internal/PairSerializer;", "<init>", "(Lkotlinx/serialization/KSerializer;Lkotlinx/serialization/KSerializer;)V", true, tuple_serializer_init),
    ne!("Lkotlinx/serialization/internal/PairSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, tuple_serializer_deserialize),
    ne!("Lkotlinx/serialization/internal/TripleSerializer;", "<init>", "(Lkotlinx/serialization/KSerializer;Lkotlinx/serialization/KSerializer;Lkotlinx/serialization/KSerializer;)V", true, tuple_serializer_init),
    ne!("Lkotlinx/serialization/internal/TripleSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, tuple_serializer_deserialize),
    ne!("Lkotlinx/serialization/json/JsonArrayBuilder;", "<init>", "()V", true, json_array_builder_init),
    ne!("Lkotlinx/serialization/json/JsonArrayBuilder;", "build", "()Lkotlinx/serialization/json/JsonArray;", true, json_array_builder_build),
    ne!("Lkotlinx/serialization/json/JsonArrayBuilder;", "add", "(Lkotlinx/serialization/json/JsonElement;)Z", true, json_array_builder_add),
    ne!("Lkotlinx/serialization/protobuf/ProtoNumber;", "number", "()I", true, proto_number_number),
    ne!("Lkotlinx/serialization/internal/ReferenceArraySerializer;", "<init>", "(Lkotlin/reflect/KClass;Lkotlinx/serialization/KSerializer;)V", true, reference_array_serializer_init),
    ne!("Lkotlinx/serialization/internal/ReferenceArraySerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, reference_array_serializer_deserialize),
    ne!("Lkotlinx/serialization/json/JsonKt;", "Json$default", "(Lkotlinx/serialization/json/Json;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Lkotlinx/serialization/json/Json;", false, json_builder_default),
    ne!("Lkotlinx/serialization/json/JsonBuilder;", "setIgnoreUnknownKeys", "(Z)V", true, json_builder_set_ignore_unknown_keys),
    ne!("Lkotlinx/serialization/json/JsonBuilder;", "setLenient", "(Z)V", true, json_builder_set_lenient),
    ne!("Lkotlinx/serialization/json/JsonBuilder;", "setEncodeDefaults", "(Z)V", true, json_builder_set_encode_defaults),
    ne!("Lkotlinx/serialization/json/JsonKt;", "Json", "(Lkotlinx/serialization/json/Json;Lkotlin/jvm/functions/Function1;)Lkotlinx/serialization/json/Json;", false, json_builder_from),
    ne!("Lkotlinx/serialization/json/JsonBuilder;", "setExplicitNulls", "(Z)V", true, json_builder_set_explicit_nulls),
    ne!("Lkotlinx/serialization/json/JsonBuilder;", "setCoerceInputValues", "(Z)V", true, json_builder_set_coerce_input_values),
    ne!("Lkotlinx/serialization/json/JsonBuilder;", "setSerializersModule", "(Lkotlinx/serialization/modules/SerializersModule;)V", true, json_builder_set_serializers_module),
    ne!("Lkotlinx/serialization/json/JsonBuilder;", "setAllowSpecialFloatingPointValues", "(Z)V", true, json_builder_set_allow_special_floating_point_values),
    ne!("Lkotlinx/serialization/json/JsonBuilder;", "setPrettyPrint", "(Z)V", true, json_builder_set_pretty_print),
    ne!("Lkotlinx/serialization/json/JsonBuilder;", "setAllowTrailingComma", "(Z)V", true, json_builder_set_allow_trailing_comma),
    ne!("Lkotlinx/serialization/json/JsonBuilder;", "setUseArrayPolymorphism", "(Z)V", true, json_builder_set_use_array_polymorphism),
    ne!("Lkotlinx/serialization/json/JsonBuilder;", "getSerializersModule", "()Lkotlinx/serialization/modules/SerializersModule;", true, serializers_module_alloc),
    ne!("Lkotlinx/serialization/json/JvmStreamsKt;", "decodeFromStream", "(Lkotlinx/serialization/json/Json;Lkotlinx/serialization/DeserializationStrategy;Ljava/io/InputStream;)Ljava/lang/Object;", false, jvm_streams_decode),
    ne!("Lkotlinx/serialization/descriptors/SerialDescriptorsKt;", "PrimitiveSerialDescriptor", "(Ljava/lang/String;Lkotlinx/serialization/descriptors/PrimitiveKind;)Lkotlinx/serialization/descriptors/SerialDescriptor;", false, primitive_serial_descriptor),
    ne!("Lkotlinx/serialization/descriptors/SerialDescriptorsKt;", "buildClassSerialDescriptor$default", "(Ljava/lang/String;[Lkotlinx/serialization/descriptors/SerialDescriptor;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Lkotlinx/serialization/descriptors/SerialDescriptor;", false, build_class_descriptor_default),
    ne!("Lkotlinx/serialization/SealedClassSerializer;", "<init>", "(Ljava/lang/String;Lkotlin/reflect/KClass;[Lkotlin/reflect/KClass;[Lkotlinx/serialization/KSerializer;[Ljava/lang/annotation/Annotation;)V", true, sealed_serializer_init),
    ne!("Lkotlinx/serialization/SealedClassSerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, sealed_serializer_descriptor),
    ne!("Lkotlinx/serialization/SealedClassSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, sealed_serializer_deserialize),
    ne!("Lkotlinx/serialization/SealedClassSerializer;", "serialize", "(Lkotlinx/serialization/encoding/Encoder;Ljava/lang/Object;)V", true, sealed_serializer_serialize),
    ne!("Lkotlinx/serialization/internal/ObjectSerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, object_serializer_descriptor),
    ne!("Lkotlinx/serialization/internal/ObjectSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, object_serializer_deserialize),
    ne!("Lkotlinx/serialization/internal/ObjectSerializer;", "serialize", "(Lkotlinx/serialization/encoding/Encoder;Ljava/lang/Object;)V", true, object_serializer_serialize),
    ne!("Lkotlinx/serialization/json/internal/StreamingJsonDecoder;", "decodeInline", "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/Decoder;", true, coder_inline),
    ne!("Lkotlinx/serialization/encoding/Decoder;", "decodeInline", "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/Decoder;", true, coder_inline),
    ne!("Lkotlinx/serialization/json/internal/StreamingJsonEncoder;", "encodeInline", "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/Encoder;", true, coder_inline),
    ne!("Lkotlinx/serialization/encoding/Encoder;", "encodeInline", "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/Encoder;", true, coder_inline),
    ne!("Lkotlinx/serialization/json/internal/StreamingJsonDecoder;", "decodeInlineElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Lkotlinx/serialization/encoding/Decoder;", true, dec_decode_inline_element),
    ne!("Lkotlinx/serialization/internal/ObjectSerializer;", "<init>", "(Ljava/lang/String;Ljava/lang/Object;[Ljava/lang/annotation/Annotation;)V", true, object_serializer_init),
    ne!("Lkotlinx/serialization/internal/EnumsKt;", "createSimpleEnumSerializer", "(Ljava/lang/String;[Ljava/lang/Enum;)Lkotlinx/serialization/KSerializer;", false, enum_serializer_create),
    ne!("Lkotlinx/serialization/json/JsonElementSerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, json_element_serializer_descriptor),
    ne!("Lkotlinx/serialization/json/JsonElementSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Lkotlinx/serialization/json/JsonElement;", true, json_element_serializer_deserialize),
    // wasm: the compiler-generated bridge method used by 1.6 sources has an
    // Object return type; without it the INSTANCE serializer looks unsupported.
    ne!("Lkotlinx/serialization/json/JsonElementSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, json_element_serializer_deserialize),
    ne!("Lkotlinx/serialization/json/JsonElementSerializer;", "serialize", "(Lkotlinx/serialization/encoding/Encoder;Lkotlinx/serialization/json/JsonElement;)V", true, json_element_serializer_serialize),
    ne!("Lkotlinx/serialization/json/JsonElementSerializer;", "serialize", "(Lkotlinx/serialization/encoding/Encoder;Ljava/lang/Object;)V", true, json_element_serializer_serialize),
    ne!("Lkotlinx/serialization/json/JsonPrimitiveSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Lkotlinx/serialization/json/JsonPrimitive;", true, json_element_serializer_deserialize),
    ne!("Lkotlinx/serialization/json/JsonPrimitiveSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, json_element_serializer_deserialize),
    ne!("Lkotlinx/serialization/json/JsonPrimitiveSerializer;", "serialize", "(Lkotlinx/serialization/encoding/Encoder;Lkotlinx/serialization/json/JsonPrimitive;)V", true, json_element_serializer_serialize),
    ne!("Lkotlinx/serialization/json/JsonPrimitiveSerializer;", "serialize", "(Lkotlinx/serialization/encoding/Encoder;Ljava/lang/Object;)V", true, json_element_serializer_serialize),
    ne!("Lkotlinx/serialization/internal/EnumSerializer;", "serialize", "(Lkotlinx/serialization/encoding/Encoder;Ljava/lang/Object;)V", true, enum_serializer_serialize),
    ne!("Lkotlinx/serialization/internal/EnumSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, enum_serializer_deserialize),
    ne!("Lkotlinx/serialization/internal/EnumSerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, enum_serializer_descriptor),
    ne!("Lkotlinx/serialization/internal/EnumsKt;", "createAnnotatedEnumSerializer", "(Ljava/lang/String;[Ljava/lang/Enum;[Ljava/lang/String;[[Ljava/lang/annotation/Annotation;[Ljava/lang/annotation/Annotation;)Lkotlinx/serialization/KSerializer;", false, enum_serializer_create),
    ne!("Lkotlinx/serialization/internal/LinkedHashSetSerializer;", "<init>", "(Lkotlinx/serialization/KSerializer;)V", true, serializer_opaque_init),
    ne!("Lkotlinx/serialization/modules/PolymorphicModuleBuilder;", "<init>", "(Lkotlin/reflect/KClass;Lkotlinx/serialization/KSerializer;)V", true, polymorphic_module_builder_init),
    ne!("Lkotlinx/serialization/modules/PolymorphicModuleBuilder;", "subclass", "(Lkotlin/reflect/KClass;Lkotlinx/serialization/KSerializer;)V", true, polymorphic_module_builder_subclass),
    ne!("Lkotlinx/serialization/modules/PolymorphicModuleBuilder;", "buildTo", "(Lkotlinx/serialization/modules/SerializersModuleBuilder;)V", true, polymorphic_module_builder_build_to),
    ne!("Lkotlinx/serialization/modules/PolymorphicModuleBuilder;", "defaultDeserializer", "(Lkotlin/jvm/functions/Function1;)V", true, polymorphic_module_builder_default_deserializer),
    ne!("Lkotlinx/serialization/ContextualSerializer;", "<init>", "(Lkotlin/reflect/KClass;Lkotlinx/serialization/KSerializer;[Lkotlinx/serialization/KSerializer;)V", true, serializer_opaque_init),
    ne!("Lkotlinx/serialization/json/Json$Default;", "parseToJsonElement", "(Ljava/lang/String;)Lkotlinx/serialization/json/JsonElement;", true, json_parse_to_element),
    ne!("Lkotlinx/serialization/modules/SerializersModuleBuilder;", "<init>", "()V", true, serializers_module_builder_init),
    ne!("Lkotlinx/serialization/modules/SerializersModuleBuilder;", "build", "()Lkotlinx/serialization/modules/SerializersModule;", true, serializers_module_builder_build),
    ne!("Lkotlinx/serialization/modules/SerializersModuleBuilder;", "contextual", "(Lkotlin/reflect/KClass;Lkotlin/jvm/functions/Function1;)V", true, json_builder_set),
    ne!("Lkotlinx/serialization/modules/SerializersModuleKt;", "plus", "(Lkotlinx/serialization/modules/SerializersModule;Lkotlinx/serialization/modules/SerializersModule;)Lkotlinx/serialization/modules/SerializersModule;", false, serializers_module_plus),
    // wasm: EmptySerializersModule() used by ProtoBuf default constructor.
    ne!("Lkotlinx/serialization/modules/SerializersModuleBuildersKt;", "EmptySerializersModule", "()Lkotlinx/serialization/modules/SerializersModule;", false, serializers_module_alloc),
    ne!("Lkotlinx/serialization/modules/SerializersModuleKt;", "getEmptySerializersModule", "()Lkotlinx/serialization/modules/SerializersModule;", false, serializers_module_alloc),
    ne!("Lkotlinx/serialization/internal/InlineClassDescriptor;", "<init>", "(Ljava/lang/String;Lkotlinx/serialization/internal/GeneratedSerializer;)V", true, inline_class_descriptor_init),
    ne!("Lkotlinx/serialization/internal/InlineClassDescriptor;", "addElement", "(Ljava/lang/String;Z)V", true, inline_class_descriptor_add_element),
    ne!("Lkotlinx/serialization/PolymorphicSerializer;", "<init>", "(Lkotlin/reflect/KClass;[Ljava/lang/annotation/Annotation;)V", true, polymorphic_serializer_init),
    ne!("Lkotlinx/serialization/PolymorphicSerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, polymorphic_deserialize),
    ne!("Lkotlinx/serialization/PolymorphicSerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, polymorphic_get_descriptor),
    ne!("Lkotlinx/serialization/SerializationException;", "<init>", "(Ljava/lang/String;)V", true, serializer_opaque_init),
    ne!("Lkotlinx/serialization/json/JsonClassDiscriminator;", "discriminator", "()Ljava/lang/String;", true, json_class_discriminator),
    ne!("Lkotlinx/serialization/json/JsonElementBuildersKt;", "putJsonObject", "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Lkotlin/jvm/functions/Function1;)Lkotlinx/serialization/json/JsonElement;", false, json_builder_put_json_object),
    ne!("Lkotlinx/serialization/json/JsonElementBuildersKt;", "putJsonArray", "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Lkotlin/jvm/functions/Function1;)Lkotlinx/serialization/json/JsonElement;", false, json_builder_put_json_array),
    ne!("Lkotlinx/serialization/json/JsonElementBuildersKt;", "add", "(Lkotlinx/serialization/json/JsonArrayBuilder;Ljava/lang/String;)Z", false, json_array_add_string),
    ne!("Lkotlinx/serialization/json/JsonElementBuildersKt;", "addAllStrings", "(Lkotlinx/serialization/json/JsonArrayBuilder;Ljava/util/Collection;)Z", false, json_array_add_all_strings),
    ne!("Lkotlinx/serialization/json/JsonElementBuildersKt;", "addJsonObject", "(Lkotlinx/serialization/json/JsonArrayBuilder;Lkotlin/jvm/functions/Function1;)Z", false, json_array_add_json_object),
    ne!("Lkotlinx/serialization/json/JsonElementBuildersKt;", "put", "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Ljava/lang/Boolean;)Lkotlinx/serialization/json/JsonElement;", false, json_builder_put_bool),
    ne!("Lkotlinx/serialization/json/JsonElementBuildersKt;", "put", "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Ljava/lang/Void;)Lkotlinx/serialization/json/JsonElement;", false, json_builder_put_null),
    ne!("Lkotlinx/serialization/json/JsonElementKt;", "getInt", "(Lkotlinx/serialization/json/JsonPrimitive;)I", false, json_primitive_int),
    ne!("Lkotlinx/serialization/json/JsonElementKt;", "getIntOrNull", "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/Integer;", false, json_primitive_int_or_null),
    ne!("Lkotlinx/serialization/json/JsonElementKt;", "getLong", "(Lkotlinx/serialization/json/JsonPrimitive;)J", false, json_primitive_long),
    ne!("Lkotlinx/serialization/json/JsonElementKt;", "getLongOrNull", "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/Long;", false, json_primitive_long_or_null),
    ne!("Lkotlinx/serialization/json/JsonElementKt;", "getFloat", "(Lkotlinx/serialization/json/JsonPrimitive;)F", false, json_primitive_float),
    ne!("Lkotlinx/serialization/json/JsonElementKt;", "getFloatOrNull", "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/Float;", false, json_primitive_float_or_null),
    ne!("Lkotlinx/serialization/json/JsonElementKt;", "getDouble", "(Lkotlinx/serialization/json/JsonPrimitive;)D", false, json_primitive_double),
    ne!("Lkotlinx/serialization/json/JsonElementKt;", "getDoubleOrNull", "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/Double;", false, json_primitive_double_or_null),
    ne!("Lkotlinx/serialization/json/JsonElementKt;", "getBoolean", "(Lkotlinx/serialization/json/JsonPrimitive;)Z", false, json_primitive_bool),
    ne!("Lkotlinx/serialization/json/JsonElementKt;", "getBooleanOrNull", "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/Boolean;", false, json_primitive_bool_or_null),
    ne!("Lkotlinx/serialization/json/JsonElementKt;", "JsonPrimitive", "(Ljava/lang/Boolean;)Lkotlinx/serialization/json/JsonPrimitive;", false, json_primitive_of_bool),
    ne!("Lkotlinx/serialization/json/JsonElementKt;", "JsonPrimitive", "(Ljava/lang/Number;)Lkotlinx/serialization/json/JsonPrimitive;", false, json_primitive_of_number),
    ne!("Lkotlinx/serialization/json/JsonObject;", "entrySet", "()Ljava/util/Set;", true, json_object_entry_set),
    ne!("Lkotlinx/serialization/json/JsonObject;", "size", "()I", true, json_object_size),
    ne!("Lkotlinx/serialization/json/JsonObject;", "isEmpty", "()Z", true, json_object_is_empty),
    ne!("Lkotlinx/serialization/json/JsonArray;", "isEmpty", "()Z", true, json_array_is_empty),
    ne!("Lkotlinx/serialization/internal/ArrayListSerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, array_list_serializer_descriptor),
    ne!("Lkotlinx/serialization/builtins/BuiltinSerializersKt;", "ListSerializer", "(Lkotlinx/serialization/KSerializer;)Lkotlinx/serialization/KSerializer;", false, list_serializer),
    ne!("Lkotlinx/serialization/builtins/BuiltinSerializersKt;", "MapSerializer", "(Lkotlinx/serialization/KSerializer;Lkotlinx/serialization/KSerializer;)Lkotlinx/serialization/KSerializer;", false, map_serializer),
    ne!("Lkotlinx/serialization/builtins/BuiltinSerializersKt;", "serializer", "(Lkotlin/jvm/internal/StringCompanionObject;)Lkotlinx/serialization/KSerializer;", false, string_serializer_of),
    // wasm: ByteArraySerializer builtin & methods (MANGA Plus ProtoBuf etc.).
    ne!("Lkotlinx/serialization/builtins/BuiltinSerializersKt;", "ByteArraySerializer", "()Lkotlinx/serialization/KSerializer;", false, byte_array_serializer_of),
    ne!("Lkotlinx/serialization/internal/ByteArraySerializer;", "getDescriptor", "()Lkotlinx/serialization/descriptors/SerialDescriptor;", true, byte_array_serializer_descriptor),
    ne!("Lkotlinx/serialization/internal/ByteArraySerializer;", "deserialize", "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;", true, byte_array_serializer_deserialize),
    ne!("Lkotlinx/serialization/internal/AbstractCollectionSerializer;", "merge", "(Lkotlinx/serialization/encoding/Decoder;Ljava/lang/Object;)Ljava/lang/Object;", true, abstract_collection_serializer_merge),
    ne!("Lkotlinx/serialization/protobuf/ProtoIntegerType;", "values", "()[Lkotlinx/serialization/protobuf/ProtoIntegerType;", false, proto_int_values),
    ne!("Lkotlinx/serialization/protobuf/ProtoType;", "type", "()Lkotlinx/serialization/protobuf/ProtoIntegerType;", true, proto_type_type),
    ne!("Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;", "pushClassAnnotation", "(Ljava/lang/annotation/Annotation;)V", true, descriptor_push_class_annotation),
    // wasm: kotlinx.serialization.encoding.AbstractDecoder defaults (for custom decoders like MANGA Plus Protobuf).
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "<init>", "()V", true, abstract_decoder_init),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeSerializableValue", "(Lkotlinx/serialization/DeserializationStrategy;)Ljava/lang/Object;", true, abstract_decoder_decode_serializable_value),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeSerializableValue", "(Lkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;", true, abstract_decoder_decode_serializable_value),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "beginStructure", "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/CompositeDecoder;", true, abstract_decoder_begin_structure),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "endStructure", "(Lkotlinx/serialization/descriptors/SerialDescriptor;)V", true, abstract_decoder_end_structure),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeSequentially", "()Z", true, abstract_decoder_decode_sequentially),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeCollectionSize", "(Lkotlinx/serialization/descriptors/SerialDescriptor;)I", true, abstract_decoder_decode_collection_size),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeNotNullMark", "()Z", true, abstract_decoder_decode_not_null_mark),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeNull", "()Ljava/lang/Void;", true, abstract_decoder_decode_null),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeBooleanElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Z", true, abstract_decoder_decode_boolean_elem),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeByteElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)B", true, abstract_decoder_decode_byte_elem),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeShortElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)S", true, abstract_decoder_decode_short_elem),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeIntElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)I", true, abstract_decoder_decode_int_elem),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeLongElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)J", true, abstract_decoder_decode_long_elem),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeFloatElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)F", true, abstract_decoder_decode_float_elem),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeDoubleElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)D", true, abstract_decoder_decode_double_elem),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeStringElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Ljava/lang/String;", true, abstract_decoder_decode_string_elem),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeSerializableElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;", true, abstract_decoder_decode_serializable_elem),
    ne!("Lkotlinx/serialization/encoding/AbstractDecoder;", "decodeNullableSerializableElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;", true, abstract_decoder_decode_nullable_serializable_elem),
    ne!("Lkotlinx/serialization/encoding/AbstractEncoder;", "<init>", "()V", true, abstract_decoder_init),
];

// wasm: AbstractDecoder default implementations per kotlinx.serialization.encoding.AbstractDecoder.
fn abstract_decoder_init(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}
fn abstract_decoder_begin_structure(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}
fn abstract_decoder_end_structure(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}
fn abstract_decoder_decode_sequentially(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(0))
}
fn abstract_decoder_decode_collection_size(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(-1))
}
fn abstract_decoder_decode_not_null_mark(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(1))
}
fn abstract_decoder_decode_null(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}
fn abstract_decoder_decode_serializable_value(vm: &mut Vm, args: &[JValue]) -> R {
    inv_virt(
        vm,
        args[1],
        "deserialize",
        "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;",
        &[args[0]],
    )
}
fn abstract_decoder_decode_boolean_elem(vm: &mut Vm, args: &[JValue]) -> R {
    inv_virt(vm, args[0], "decodeBoolean", "()Z", &[])
}
fn abstract_decoder_decode_byte_elem(vm: &mut Vm, args: &[JValue]) -> R {
    inv_virt(vm, args[0], "decodeByte", "()B", &[])
}
fn abstract_decoder_decode_short_elem(vm: &mut Vm, args: &[JValue]) -> R {
    inv_virt(vm, args[0], "decodeShort", "()S", &[])
}
fn abstract_decoder_decode_int_elem(vm: &mut Vm, args: &[JValue]) -> R {
    inv_virt(vm, args[0], "decodeInt", "()I", &[])
}
fn abstract_decoder_decode_long_elem(vm: &mut Vm, args: &[JValue]) -> R {
    inv_virt(vm, args[0], "decodeLong", "()J", &[])
}
fn abstract_decoder_decode_float_elem(vm: &mut Vm, args: &[JValue]) -> R {
    inv_virt(vm, args[0], "decodeFloat", "()F", &[])
}
fn abstract_decoder_decode_double_elem(vm: &mut Vm, args: &[JValue]) -> R {
    inv_virt(vm, args[0], "decodeDouble", "()D", &[])
}
fn abstract_decoder_decode_string_elem(vm: &mut Vm, args: &[JValue]) -> R {
    inv_virt(vm, args[0], "decodeString", "()Ljava/lang/String;", &[])
}
fn abstract_decoder_decode_serializable_elem(vm: &mut Vm, args: &[JValue]) -> R {
    let prev = args.get(4).copied().unwrap_or(JValue::Null);
    inv_virt(
        vm,
        args[0],
        "decodeSerializableValue",
        "(Lkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;",
        &[args[3], prev],
    )
}
fn abstract_decoder_decode_nullable_serializable_elem(vm: &mut Vm, args: &[JValue]) -> R {
    let not_null = inv_virt(vm, args[0], "decodeNotNullMark", "()Z", &[])?;
    if bool_of(vm, not_null) {
        abstract_decoder_decode_serializable_elem(vm, args)
    } else {
        inv_virt(vm, args[0], "decodeNull", "()Ljava/lang/Void;", &[])
    }
}

/// `UnknownFieldException.<init>(index)` — allocated but never thrown in the
/// sequential decode path.
pub(crate) fn descriptor_init_placeholder(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    let _ = n;
    Ok(JValue::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Context;

    #[test]
    fn json_tree_accessors_parse_and_navigate() {
        let data = std::fs::read("fixtures/classes.dex").unwrap();
        let mut ctx = Context::new(&data).unwrap();
        let vm = ctx.vm();
        let json = alloc(vm, "Lkotlinx/serialization/json/Json;", Native::Opaque).unwrap();
        let text = new_str(vm, r#"{"name":"Dex","items":[1,2]}"#);
        let root = json_parse_to_element(vm, &[json, text]).unwrap();
        assert_eq!(json_element_get_object(vm, &[root]).unwrap(), root);

        let key = new_str(vm, "name");
        let name = json_object_get(vm, &[root, key]).unwrap();
        let content = json_primitive_content(vm, &[name]).unwrap();
        assert_eq!(jstr(vm, content).unwrap(), "Dex");

        let key = new_str(vm, "items");
        let items = json_object_get(vm, &[root, key]).unwrap();
        assert_eq!(json_element_get_array(vm, &[items]).unwrap(), items);
        assert_eq!(json_array_size(vm, &[items]).unwrap(), JValue::Int(2));
        let first = json_array_get(vm, &[items, JValue::Int(0)]).unwrap();
        let content = json_primitive_content(vm, &[first]).unwrap();
        assert_eq!(jstr(vm, content).unwrap(), "1");

        let iterator = json_array_iterator(vm, &[items]).unwrap();
        assert_eq!(iter_has_next(vm, &[iterator]).unwrap(), JValue::Int(1));
    }

    #[test]
    fn generated_dex_serializer_encodes_through_host_runtime() {
        let apk =
            std::fs::read("fixtures/tachiyomi-vi.moetruyen-v1.6.8.apk").expect("moetruyen fixture");
        let mut ctx = Context::new(&apk).expect("load fixture");

        let model_class = ctx.vm().ensure_class_by_desc("Li;").expect("model class");
        let model = ctx.vm().alloc_instance(model_class).expect("model");
        let name = ctx.vm().alloc_string("Action");
        let id = ctx.vm().alloc_string("1");
        ctx.invoke_on(
            model,
            "<init>",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[name, id],
        )
        .expect("model constructor");

        let serializer_class = ctx
            .vm()
            .ensure_class_by_desc("Lg;")
            .expect("serializer class");
        let serializer = ctx
            .vm()
            .alloc_instance(serializer_class)
            .expect("serializer");
        let encoded = run_serializer_encode(
            ctx.vm(),
            JValue::Obj(serializer),
            JValue::Obj(model),
            crate::vm::object::JsonConfig::default(),
        )
            .expect("generated serializer");
        assert_eq!(
            encoded,
            JsonVal::Object(vec![
                ("name".into(), JsonVal::Str("Action".into())),
                ("id".into(), JsonVal::Str("1".into())),
            ])
        );
    }
}

#[cfg(test)]
mod static_field_tests {
    use crate::vm::Vm;

    #[test]
    fn json_companions_resolve() {
        let mut vm = Vm::new(Vec::new(), Box::new(Vec::new())).unwrap();
        for name in ["JsonElement", "JsonObject", "JsonArray", "JsonPrimitive"] {
            let class = format!("Lkotlinx/serialization/json/{name};");
            let companion = format!("Lkotlinx/serialization/json/{name}$Companion;");
            let id = vm.ensure_class_by_desc(&class).unwrap();
            let key = (vm.intern("Companion"), vm.intern(&companion));
            assert!(
                vm.classes[id as usize].static_fields.contains_key(&key),
                "{name}"
            );
        }
    }
}
