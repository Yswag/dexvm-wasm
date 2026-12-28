//! kotlin.io.encoding.Base64 host shim.
//!
//! Mirrors Kotlin's RFC 4648/2045/1421 implementation, including the
//! `PaddingOption` variants and Mime/Pem line handling.

use crate::vm::native::*;

const BITS_PER_BYTE: i32 = 8;
const BITS_PER_SYMBOL: i32 = 6;

const PADDING_PRESENT: i32 = 0;
const PADDING_ABSENT: i32 = 1;
const PADDING_PRESENT_OPTIONAL: i32 = 2;
const PADDING_ABSENT_OPTIONAL: i32 = 3;

#[derive(Clone, Copy)]
pub(crate) struct Base64Cfg {
    pub url_safe: bool,
    pub mime: bool,
    pub line_len: i32,
    pub padding: i32,
}

const DEFAULT_CFG: Base64Cfg = Base64Cfg {
    url_safe: false,
    mime: false,
    line_len: -1,
    padding: PADDING_PRESENT,
};
const URLSAFE_CFG: Base64Cfg = Base64Cfg {
    url_safe: true,
    mime: false,
    line_len: -1,
    padding: PADDING_PRESENT,
};
const MIME_CFG: Base64Cfg = Base64Cfg {
    url_safe: false,
    mime: true,
    line_len: 76,
    padding: PADDING_PRESENT,
};
const PEM_CFG: Base64Cfg = Base64Cfg {
    url_safe: false,
    mime: true,
    line_len: 64,
    padding: PADDING_PRESENT,
};

fn base64_cfg(vm: &Vm, value: JValue) -> Option<Base64Cfg> {
    match payload(vm, value) {
        Some(Native::Base64(cfg)) => Some(*cfg),
        _ => None,
    }
}

fn padding_from_option(vm: &mut Vm, value: JValue) -> Result<i32, NatErr> {
    match payload(vm, value) {
        Some(Native::Enum { name, ordinal }) => {
            if let Some(n) = match name.as_str() {
                "PRESENT" => Some(PADDING_PRESENT),
                "ABSENT" => Some(PADDING_ABSENT),
                "PRESENT_OPTIONAL" => Some(PADDING_PRESENT_OPTIONAL),
                "ABSENT_OPTIONAL" => Some(PADDING_ABSENT_OPTIONAL),
                _ => None,
            } {
                Ok(n)
            } else {
                Ok(*ordinal)
            }
        }
        _ => Err(iae(vm, "padding option is null")),
    }
}

pub(crate) fn lazy_base64_default(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlin/io/encoding/Base64$Default;",
        Native::Base64(DEFAULT_CFG),
    )
    .unwrap_or(JValue::Null)
}

fn alloc_base64(vm: &mut Vm, cfg: Base64Cfg) -> R {
    alloc(vm, "Lkotlin/io/encoding/Base64;", Native::Base64(cfg))
}

fn base64_default_get_url_safe(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc_base64(vm, URLSAFE_CFG)
}

fn base64_default_get_mime(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc_base64(vm, MIME_CFG)
}

fn base64_default_get_pem(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc_base64(vm, PEM_CFG)
}

fn base64_with_padding(vm: &mut Vm, args: &[JValue]) -> R {
    let mut cfg = base64_cfg(vm, args[0]).ok_or_else(|| npe(vm))?;
    let option = padding_from_option(vm, args[1])?;
    if cfg.padding == option {
        return Ok(args[0]);
    }
    cfg.padding = option;
    alloc_base64(vm, cfg)
}

fn padding_option_name(ordinal: i32) -> &'static str {
    match ordinal {
        0 => "PRESENT",
        1 => "ABSENT",
        2 => "PRESENT_OPTIONAL",
        _ => "ABSENT_OPTIONAL",
    }
}

fn lazy_padding_option(vm: &mut Vm, ordinal: i32) -> JValue {
    alloc(
        vm,
        "Lkotlin/io/encoding/Base64$PaddingOption;",
        Native::Enum {
            name: padding_option_name(ordinal).into(),
            ordinal,
        },
    )
    .unwrap_or(JValue::Null)
}

pub(crate) fn lazy_base64_padding_present(vm: &mut Vm) -> JValue {
    lazy_padding_option(vm, 0)
}
pub(crate) fn lazy_base64_padding_absent(vm: &mut Vm) -> JValue {
    lazy_padding_option(vm, 1)
}
pub(crate) fn lazy_base64_padding_present_optional(vm: &mut Vm) -> JValue {
    lazy_padding_option(vm, 2)
}
pub(crate) fn lazy_base64_padding_absent_optional(vm: &mut Vm) -> JValue {
    lazy_padding_option(vm, 3)
}

fn padding_option_by_name(vm: &mut Vm, name: &str, ordinal: i32) -> Result<JValue, NatErr> {
    let desc = vm.intern("Lkotlin/io/encoding/Base64$PaddingOption;");
    let fr = crate::vm::FieldRef {
        class_desc: desc,
        name: vm.intern(name),
        ty: desc,
    };
    vm.static_field_get(fr).map_err(nat_fatal)
}

fn padding_values_fn(vm: &mut Vm, _args: &[JValue]) -> R {
    let items = vec![
        padding_option_by_name(vm, "PRESENT", 0)?,
        padding_option_by_name(vm, "ABSENT", 1)?,
        padding_option_by_name(vm, "PRESENT_OPTIONAL", 2)?,
        padding_option_by_name(vm, "ABSENT_OPTIONAL", 3)?,
    ];
    alloc_arr(
        vm,
        "Lkotlin/io/encoding/Base64$PaddingOption;",
        items.len(),
        move || ArrayData::Obj(items),
    )
}

fn encode_symbols(bytes: &[u8], cfg: Base64Cfg) -> String {
    const STD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    const URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let map = if cfg.url_safe { URL } else { STD };
    let should_pad = cfg.padding == PADDING_PRESENT || cfg.padding == PADDING_PRESENT_OPTIONAL;
    let groups_per_line = if cfg.mime && cfg.line_len > 0 {
        (cfg.line_len / 4) as usize
    } else {
        usize::MAX
    };
    let mut out = Vec::with_capacity(bytes.len().div_ceil(3) * 4 + 16);
    let mut i = 0usize;
    let mut groups_on_line = 0usize;
    while i + 2 < bytes.len() {
        let bits = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8) | bytes[i + 2] as u32;
        out.push(map[((bits >> 18) & 0x3f) as usize]);
        out.push(map[((bits >> 12) & 0x3f) as usize]);
        out.push(map[((bits >> 6) & 0x3f) as usize]);
        out.push(map[(bits & 0x3f) as usize]);
        i += 3;
        groups_on_line += 1;
        if groups_on_line == groups_per_line && i != bytes.len() {
            out.extend_from_slice(b"\r\n");
            groups_on_line = 0;
        }
    }
    match bytes.len() - i {
        1 => {
            let bits = (bytes[i] as u32) << 4;
            out.push(map[((bits >> 6) & 0x3f) as usize]);
            out.push(map[(bits & 0x3f) as usize]);
            if should_pad {
                out.extend_from_slice(b"==");
            }
        }
        2 => {
            let bits = ((bytes[i] as u32) << 10) | ((bytes[i + 1] as u32) << 2);
            out.push(map[((bits >> 12) & 0x3f) as usize]);
            out.push(map[((bits >> 6) & 0x3f) as usize]);
            out.push(map[(bits & 0x3f) as usize]);
            if should_pad {
                out.push(b'=');
            }
        }
        _ => {}
    }
    // All emitted bytes are ASCII.
    String::from_utf8(out).unwrap_or_default()
}

fn decode_map_for(cfg: Base64Cfg) -> [i32; 256] {
    let mut map = [-1i32; 256];
    let alpha = if cfg.url_safe {
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_"
    } else {
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
    };
    for (i, &b) in alpha.iter().enumerate() {
        map[b as usize] = i as i32;
    }
    map[b'=' as usize] = -2;
    map
}

fn skip_illegal_if_mime(src: &[u8], mut idx: usize, end: usize, cfg: Base64Cfg, map: &[i32; 256]) -> usize {
    if !cfg.mime {
        return idx;
    }
    while idx < end {
        let symbol = src[idx] as usize;
        if map[symbol] != -1 {
            return idx;
        }
        idx += 1;
    }
    idx
}

fn check_padding_allowed(vm: &mut Vm, cfg: Base64Cfg, pad_index: usize) -> Result<(), NatErr> {
    if cfg.padding == PADDING_ABSENT {
        return Err(iae(
            vm,
            format!("The padding option is set to ABSENT, but the input has a pad character at index {pad_index}"),
        ));
    }
    Ok(())
}

fn handle_padding(
    vm: &mut Vm,
    src: &[u8],
    pad_index: usize,
    end: usize,
    byte_start: i32,
    cfg: Base64Cfg,
    map: &[i32; 256],
) -> Result<usize, NatErr> {
    if byte_start == -BITS_PER_BYTE {
        Err(iae(vm, format!("Redundant pad character at index {pad_index}")))
    } else if byte_start == -BITS_PER_BYTE + BITS_PER_SYMBOL {
        Ok(pad_index + 1)
    } else if byte_start == -BITS_PER_BYTE + 2 * BITS_PER_SYMBOL - BITS_PER_BYTE {
        check_padding_allowed(vm, cfg, pad_index)?;
        let second = skip_illegal_if_mime(src, pad_index + 1, end, cfg, map);
        if second == end || src[second] != b'=' {
            return Err(iae(
                vm,
                format!("Missing one pad character at index {second}"),
            ));
        }
        Ok(second + 1)
    } else if byte_start == -BITS_PER_BYTE + 3 * BITS_PER_SYMBOL - 2 * BITS_PER_BYTE {
        check_padding_allowed(vm, cfg, pad_index)?;
        Ok(pad_index + 1)
    } else {
        Err(iae(vm, "Unreachable"))
    }
}

fn decode_bytes(vm: &mut Vm, src: &[u8], cfg: Base64Cfg) -> Result<Vec<u8>, NatErr> {
    let end = src.len();
    let map = decode_map_for(cfg);
    let mut out = Vec::with_capacity(end / 4 * 3 + 3);
    let mut payload: u32 = 0;
    let mut byte_start: i32 = -BITS_PER_BYTE;
    let mut idx = 0usize;
    let mut has_padding = false;
    while idx < end {
        let symbol = src[idx] as usize;
        let symbol_bits = map[symbol];
        if symbol_bits < 0 {
            if symbol_bits == -2 {
                has_padding = true;
                idx = handle_padding(vm, src, idx, end, byte_start, cfg, &map)?;
                break;
            } else if cfg.mime {
                idx += 1;
                continue;
            } else {
                return Err(iae(
                    vm,
                    format!(
                        "Invalid symbol '{}'({:o}) at index {}",
                        (symbol as u8) as char,
                        symbol,
                        idx
                    ),
                ));
            }
        } else {
            idx += 1;
        }
        payload = (payload << BITS_PER_SYMBOL) | symbol_bits as u32;
        byte_start += BITS_PER_SYMBOL;
        if byte_start >= 0 {
            out.push((payload >> byte_start) as u8);
            payload &= (1u32 << byte_start) - 1;
            byte_start -= BITS_PER_BYTE;
        }
    }
    if byte_start == -BITS_PER_BYTE + BITS_PER_SYMBOL {
        return Err(iae(vm, "The last unit of input does not have enough bits"));
    }
    if byte_start != -BITS_PER_BYTE && !has_padding && cfg.padding == PADDING_PRESENT {
        return Err(iae(
            vm,
            "The padding option is set to PRESENT, but the input is not properly padded",
        ));
    }
    if payload != 0 {
        return Err(iae(vm, "The pad bits must be zeros"));
    }
    idx = skip_illegal_if_mime(src, idx, end, cfg, &map);
    if idx < end {
        let symbol = src[idx] as u8;
        return Err(iae(
            vm,
            format!(
                "Symbol '{}'({:o}) at index {} is prohibited after the pad character",
                symbol as char,
                symbol,
                idx.saturating_sub(1)
            ),
        ));
    }
    Ok(out)
}

fn base64_bytes_from_arg(vm: &mut Vm, value: JValue) -> Result<Vec<u8>, NatErr> {
    match payload(vm, value) {
        Some(Native::Array(ArrayData::Byte(bytes))) => {
            Ok(bytes.iter().map(|b| *b as u8).collect())
        }
        _ => Err(npe(vm)),
    }
}

fn base64_decode_impl(
    vm: &mut Vm,
    receiver: JValue,
    source: &[u8],
    start: i32,
    end: i32,
) -> R {
    let cfg = base64_cfg(vm, receiver).ok_or_else(|| npe(vm))?;
    if start < 0 || end < 0 || start > end || end as usize > source.len() {
        return Err(ioobe(vm, if start < 0 { start } else { end }));
    }
    let result = decode_bytes(vm, &source[start as usize..end as usize], cfg)?;
    alloc_arr(vm, "B", result.len(), move || {
        ArrayData::Byte(result.iter().map(|b| *b as i8).collect())
    })
}

fn base64_decode_chars(vm: &mut Vm, receiver: JValue, source: &str, start: i32, end: i32) -> R {
    let units: Vec<u16> = source.encode_utf16().collect();
    if start < 0 || end < 0 || start > end || end as usize > units.len() {
        return Err(ioobe(vm, if start < 0 { start } else { end }));
    }
    let mut bytes = Vec::with_capacity((end - start) as usize);
    for &u in &units[start as usize..end as usize] {
        if u <= 0xFF {
            bytes.push(u as u8);
        } else {
            bytes.push(0x3F);
        }
    }
    let cfg = base64_cfg(vm, receiver).ok_or_else(|| npe(vm))?;
    let result = decode_bytes(vm, &bytes, cfg)?;
    alloc_arr(vm, "B", result.len(), move || {
        ArrayData::Byte(result.iter().map(|b| *b as i8).collect())
    })
}

fn base64_decode_bytes_method(vm: &mut Vm, args: &[JValue]) -> R {
    let source = base64_bytes_from_arg(vm, args[1])?;
    base64_decode_impl(vm, args[0], &source, int_of(vm, args[2]), int_of(vm, args[3]))
}

fn base64_decode_chars_method(vm: &mut Vm, args: &[JValue]) -> R {
    let source = charseq_of(vm, args[1])?;
    base64_decode_chars(vm, args[0], &source, int_of(vm, args[2]), int_of(vm, args[3]))
}

fn base64_decode_bytes_default(vm: &mut Vm, args: &[JValue]) -> R {
    let source = base64_bytes_from_arg(vm, args[1])?;
    let mask = int_of(vm, args[4]);
    let start = if mask & 2 != 0 { 0 } else { int_of(vm, args[2]) };
    let end = if mask & 4 != 0 {
        source.len() as i32
    } else {
        int_of(vm, args[3])
    };
    base64_decode_impl(vm, args[0], &source, start, end)
}

fn base64_decode_chars_default(vm: &mut Vm, args: &[JValue]) -> R {
    let source = charseq_of(vm, args[1])?;
    let len = source.encode_utf16().count() as i32;
    let mask = int_of(vm, args[4]);
    let start = if mask & 2 != 0 { 0 } else { int_of(vm, args[2]) };
    let end = if mask & 4 != 0 { len } else { int_of(vm, args[3]) };
    base64_decode_chars(vm, args[0], &source, start, end)
}

fn base64_encode_impl(
    vm: &mut Vm,
    receiver: JValue,
    source: &[u8],
    start: i32,
    end: i32,
) -> R {
    let cfg = base64_cfg(vm, receiver).ok_or_else(|| npe(vm))?;
    if start < 0 || end < 0 || start > end || end as usize > source.len() {
        return Err(ioobe(vm, if start < 0 { start } else { end }));
    }
    Ok(new_str(
        vm,
        &encode_symbols(&source[start as usize..end as usize], cfg),
    ))
}

fn base64_encode_method(vm: &mut Vm, args: &[JValue]) -> R {
    let source = base64_bytes_from_arg(vm, args[1])?;
    base64_encode_impl(vm, args[0], &source, int_of(vm, args[2]), int_of(vm, args[3]))
}

fn base64_encode_default(vm: &mut Vm, args: &[JValue]) -> R {
    let source = base64_bytes_from_arg(vm, args[1])?;
    let mask = int_of(vm, args[4]);
    let start = if mask & 2 != 0 { 0 } else { int_of(vm, args[2]) };
    let end = if mask & 4 != 0 {
        source.len() as i32
    } else {
        int_of(vm, args[3])
    };
    base64_encode_impl(vm, args[0], &source, start, end)
}

fn base64_encode_to_byte_array(vm: &mut Vm, args: &[JValue]) -> R {
    let source = base64_bytes_from_arg(vm, args[1])?;
    let start = int_of(vm, args[2]);
    let end = int_of(vm, args[3]);
    let cfg = base64_cfg(vm, args[0]).ok_or_else(|| npe(vm))?;
    if start < 0 || end < 0 || start > end || end as usize > source.len() {
        return Err(ioobe(vm, if start < 0 { start } else { end }));
    }
    let encoded = encode_symbols(&source[start as usize..end as usize], cfg);
    let bytes: Vec<i8> = encoded.into_bytes().into_iter().map(|b| b as i8).collect();
    alloc_arr(vm, "B", bytes.len(), move || ArrayData::Byte(bytes))
}

fn base64_encode_to_byte_array_default(vm: &mut Vm, args: &[JValue]) -> R {
    let source = base64_bytes_from_arg(vm, args[1])?;
    let mask = int_of(vm, args[4]);
    let start = if mask & 2 != 0 { 0 } else { int_of(vm, args[2]) };
    let end = if mask & 4 != 0 {
        source.len() as i32
    } else {
        int_of(vm, args[3])
    };
    let cfg = base64_cfg(vm, args[0]).ok_or_else(|| npe(vm))?;
    if start < 0 || end < 0 || start > end || end as usize > source.len() {
        return Err(ioobe(vm, if start < 0 { start } else { end }));
    }
    let encoded = encode_symbols(&source[start as usize..end as usize], cfg);
    let bytes: Vec<i8> = encoded.into_bytes().into_iter().map(|b| b as i8).collect();
    alloc_arr(vm, "B", bytes.len(), move || ArrayData::Byte(bytes))
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Lkotlin/io/encoding/Base64$Default;",
        "getUrlSafe",
        "()Lkotlin/io/encoding/Base64;",
        true,
        base64_default_get_url_safe
    ),
    ne!(
        "Lkotlin/io/encoding/Base64$Default;",
        "getMime",
        "()Lkotlin/io/encoding/Base64;",
        true,
        base64_default_get_mime
    ),
    ne!(
        "Lkotlin/io/encoding/Base64$Default;",
        "getPem",
        "()Lkotlin/io/encoding/Base64;",
        true,
        base64_default_get_pem
    ),
    ne!(
        "Lkotlin/io/encoding/Base64;",
        "withPadding",
        "(Lkotlin/io/encoding/Base64$PaddingOption;)Lkotlin/io/encoding/Base64;",
        true,
        base64_with_padding
    ),
    ne!(
        "Lkotlin/io/encoding/Base64;",
        "decode$default",
        "(Lkotlin/io/encoding/Base64;Ljava/lang/CharSequence;IIILjava/lang/Object;)[B",
        false,
        base64_decode_chars_default
    ),
    ne!(
        "Lkotlin/io/encoding/Base64;",
        "decode$default",
        "(Lkotlin/io/encoding/Base64;[BIIILjava/lang/Object;)[B",
        false,
        base64_decode_bytes_default
    ),
    ne!(
        "Lkotlin/io/encoding/Base64;",
        "decode",
        "(Ljava/lang/CharSequence;II)[B",
        true,
        base64_decode_chars_method
    ),
    ne!(
        "Lkotlin/io/encoding/Base64;",
        "decode",
        "([BII)[B",
        true,
        base64_decode_bytes_method
    ),
    ne!(
        "Lkotlin/io/encoding/Base64;",
        "encode$default",
        "(Lkotlin/io/encoding/Base64;[BIIILjava/lang/Object;)Ljava/lang/String;",
        false,
        base64_encode_default
    ),
    ne!(
        "Lkotlin/io/encoding/Base64;",
        "encode",
        "([BII)Ljava/lang/String;",
        true,
        base64_encode_method
    ),
    ne!(
        "Lkotlin/io/encoding/Base64;",
        "encodeToByteArray",
        "([BII)[B",
        true,
        base64_encode_to_byte_array
    ),
    ne!(
        "Lkotlin/io/encoding/Base64;",
        "encodeToByteArray$default",
        "(Lkotlin/io/encoding/Base64;[BIIILjava/lang/Object;)[B",
        false,
        base64_encode_to_byte_array_default
    ),
    ne!(
        "Lkotlin/io/encoding/Base64$PaddingOption;",
        "values",
        "()[Lkotlin/io/encoding/Base64$PaddingOption;",
        false,
        padding_values_fn
    ),
    ne!(
        "Lkotlin/io/encoding/Base64$PaddingOption;",
        "valueOf",
        "(Ljava/lang/String;)Lkotlin/io/encoding/Base64$PaddingOption;",
        false,
        base64_padding_value_of
    ),
];

fn base64_padding_value_of(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0])?;
    let ordinal = match name.as_str() {
        "PRESENT" => 0,
        "ABSENT" => 1,
        "PRESENT_OPTIONAL" => 2,
        "ABSENT_OPTIONAL" => 3,
        _ => return Err(iae(vm, format!("No enum constant Base64.PaddingOption.{name}"))),
    };
    padding_option_by_name(vm, &name, ordinal)
}
