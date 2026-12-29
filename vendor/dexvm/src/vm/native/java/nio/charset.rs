//! java.nio.charset.Charset host shims.

use crate::vm::native::*;

pub(crate) fn lazy_charset(vm: &mut Vm, name: &str) -> JValue {
    let Ok(class) = vm.ensure_class_by_desc("Ljava/nio/charset/Charset;") else {
        return JValue::Null;
    };
    JValue::Obj(
        vm.arena
            .alloc(class, Vec::new(), Some(Native::Str(name.to_string()))),
    )
}

pub fn lazy_charset_utf8(vm: &mut Vm) -> JValue {
    lazy_charset(vm, "UTF-8")
}
pub fn lazy_charset_iso(vm: &mut Vm) -> JValue {
    lazy_charset(vm, "ISO-8859-1")
}
pub fn lazy_charset_ascii(vm: &mut Vm) -> JValue {
    lazy_charset(vm, "US-ASCII")
}

// java.nio.charset.Charset
// ---------------------------------------------------------------------------

/// Multi-byte and windows-125x encodings; UTF-* and Latin-1 are handled apart.
pub(crate) fn legacy_encoding(name: &str) -> Option<&'static encoding_rs::Encoding> {
    let name = name.trim().to_ascii_lowercase();
    let label = match name.as_str() {
        "cp936" | "ms936" => "gbk",
        "ms950" | "cp950" => "big5",
        "ms932" | "cp932" => "shift_jis",
        other => other,
    };
    encoding_rs::Encoding::for_label(label.as_bytes())
        .filter(|e| !e.name().starts_with("UTF-") && *e != encoding_rs::REPLACEMENT)
        // for_label maps ASCII and Latin-1 onto windows-1252.
        .filter(|e| *e != encoding_rs::WINDOWS_1252 || label.contains("1252"))
}

/// Decodes bytes for a charset name without raising: UTF-8, Latin-1 / ASCII,
/// UTF-16, and every legacy encoding `legacy_encoding` knows.
pub(crate) fn decode_labeled(bytes: &[u8], name: &str) -> Option<String> {
    let up = name.trim().to_uppercase();
    if up == "UTF-8" || up == "UTF8" {
        return Some(String::from_utf8_lossy(bytes).into_owned());
    }
    if up.starts_with("ISO-8859") || up.starts_with("8859") || up.contains("LATIN") || matches!(up.as_str(), "US-ASCII" | "ASCII" | "CP819" | "L1") {
        return Some(bytes.iter().map(|&b| char::from(b)).collect());
    }
    if matches!(up.as_str(), "WINDOWS-1252" | "CP1252") {
        return Some(encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes).0.into_owned());
    }
    match up.as_str() {
        "UTF-16LE" | "UTF16LE" | "UTF_16LE" => {
            return Some(encoding_rs::UTF_16LE.decode_without_bom_handling(bytes).0.into_owned());
        }
        "UTF-16BE" | "UTF16BE" | "UTF_16BE" => {
            return Some(encoding_rs::UTF_16BE.decode_without_bom_handling(bytes).0.into_owned());
        }
        _ => {}
    }
    legacy_encoding(name).map(|e| e.decode_without_bom_handling(bytes).0.into_owned())
}

pub(crate) fn normalize_charset(name: &str) -> Option<String> {
    let up = name.trim().to_uppercase();
    let n = match up.as_str() {
        "UTF8" | "UTF_8" => "UTF-8",
        "US-ASCII" | "ASCII" | "US_ASCII" | "646" => "US-ASCII",
        "UTF-16" | "UTF16" | "UTF_16" => "UTF-16",
        "UTF-16LE" | "UTF16LE" | "UTF_16LE" => "UTF-16LE",
        "UTF-16BE" | "UTF16BE" | "UTF_16BE" => "UTF-16BE",
        "UTF-32" | "UTF32" | "UTF_32" => "UTF-32",
        "ISO-8859-1" | "ISO8859-1" | "ISO_8859-1" | "ISO8859_1" | "LATIN1" | "L1" | "8859-1"
        | "CP819" => "ISO-8859-1",
        _ => {
            if up.contains("8859") || up.starts_with("LATIN") {
                "ISO-8859-1"
            } else {
                return legacy_encoding(&up).map(|e| {
                    // Java keeps GB2312 distinct; WHATWG folds it into GBK.
                    let java = if up == "GB2312" { "GB2312" } else { e.name() };
                    java.to_string()
                });
            }
        }
    };
    Some(n.to_string())
}

pub(crate) fn charset_for_name(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0])?;
    match normalize_charset(&name) {
        Some(n) => alloc(vm, "Ljava/nio/charset/Charset;", Native::Str(n)),
        None => {
            let class = "Ljava/nio/charset/UnsupportedCharsetException;";
            Err(NatErr::Throw(vm.throwable_of(class, name)))
        }
    }
}

pub(crate) fn charset_name(vm: &mut Vm, args: &[JValue]) -> R {
    let name = match payload(vm, args[0]) {
        Some(Native::Str(s)) => s.clone(),
        _ => return Err(npe(vm)),
    };
    Ok(new_str(vm, &name))
}

pub(crate) fn charset_can_encode(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(1))
}

pub(crate) fn charset_default_charset(vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(lazy_charset_utf8(vm))
}

pub(crate) fn charset_is_supported(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0])?;
    Ok(JValue::Int(i32::from(normalize_charset(&name).is_some())))
}

pub(crate) fn charset_new_decoder(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0]).unwrap_or_default();
    alloc(vm, "Ljava/nio/charset/CharsetDecoder;", Native::Str(name))
}
pub(crate) fn charset_new_encoder(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0]).unwrap_or_default();
    alloc(vm, "Ljava/nio/charset/CharsetEncoder;", Native::Str(name))
}
pub(crate) fn codec_charset(vm: &mut Vm, args: &[JValue]) -> R {
    let name = match payload(vm, args[0]) {
        Some(Native::Str(s)) => s.clone(),
        _ => return Err(npe(vm)),
    };
    alloc(vm, "Ljava/nio/charset/Charset;", Native::Str(name))
}

/// Native methods for Ljava/nio/charset/Charset;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Ljava/nio/charset/Charset;",
        "forName",
        "(Ljava/lang/String;)Ljava/nio/charset/Charset;",
        false,
        charset_for_name
    ),
    ne!(
        "Ljava/nio/charset/Charset;",
        "name",
        "()Ljava/lang/String;",
        true,
        charset_name
    ),
    ne!(
        "Ljava/nio/charset/Charset;",
        "toString",
        "()Ljava/lang/String;",
        true,
        charset_name
    ),
    ne!(
        "Ljava/nio/charset/Charset;",
        "displayName",
        "()Ljava/lang/String;",
        true,
        charset_name
    ),
    ne!(
        "Ljava/nio/charset/Charset;",
        "displayName",
        "(Ljava/util/Locale;)Ljava/lang/String;",
        true,
        charset_name
    ),
    ne!(
        "Ljava/nio/charset/Charset;",
        "canEncode",
        "()Z",
        true,
        charset_can_encode
    ),
    ne!(
        "Ljava/nio/charset/Charset;",
        "defaultCharset",
        "()Ljava/nio/charset/Charset;",
        false,
        charset_default_charset
    ),
    ne!(
        "Ljava/nio/charset/Charset;",
        "isSupported",
        "(Ljava/lang/String;)Z",
        false,
        charset_is_supported
    ),
    ne!(
        "Ljava/nio/charset/Charset;",
        "newDecoder",
        "()Ljava/nio/charset/CharsetDecoder;",
        true,
        charset_new_decoder
    ),
    ne!(
        "Ljava/nio/charset/Charset;",
        "newEncoder",
        "()Ljava/nio/charset/CharsetEncoder;",
        true,
        charset_new_encoder
    ),
    ne!(
        "Ljava/nio/charset/CharsetDecoder;",
        "charset",
        "()Ljava/nio/charset/Charset;",
        true,
        codec_charset
    ),
    ne!(
        "Ljava/nio/charset/CharsetEncoder;",
        "charset",
        "()Ljava/nio/charset/Charset;",
        true,
        codec_charset
    ),
];
