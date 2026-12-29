//! `java.net.URLEncoder` / `URLDecoder` form encoding shims.

use crate::vm::native::*;

fn form_encode(value: &str, charset: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in encode_bytes(value, charset) {
        let b = b as u8;
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn form_decode(value: &str, charset: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                if let (Some(hi), Some(lo)) = (hi, lo) {
                    out.push((hi * 16 + lo) as u8);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    let out: Vec<i8> = out.into_iter().map(|b: u8| b as i8).collect();
    decode_bytes(&out, charset)
}

pub(crate) fn url_encoder_encode(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    let charset = jstr(vm, args[1])?;
    let encoded = form_encode(&value, &charset);
    Ok(new_str(vm, &encoded))
}

pub(crate) fn url_encoder_encode_default(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    let encoded = form_encode(&value, "UTF-8");
    Ok(new_str(vm, &encoded))
}

pub(crate) fn url_decoder_decode(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    let charset = jstr(vm, args[1])?;
    let decoded = form_decode(&value, &charset);
    Ok(new_str(vm, &decoded))
}

pub(crate) fn url_decoder_decode_default(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    let decoded = form_decode(&value, "UTF-8");
    Ok(new_str(vm, &decoded))
}

fn url_init(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[1])?;
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::URI(value));
    Ok(JValue::Null)
}

fn url_get_host(vm: &mut Vm, args: &[JValue]) -> R {
    let value = match payload(vm, args[0]) {
        Some(Native::URI(value)) => value.clone(),
        _ => return Err(npe(vm)),
    };
    if value.starts_with("resource:/") {
        return Ok(new_str(vm, ""));
    }
    let authority = value
        .split("://")
        .last()
        .and_then(|part| part.strip_prefix("//").or(Some(part)))
        .unwrap_or(&value);
    Ok(new_str(
        vm,
        authority.split(['/', ':']).next().unwrap_or(""),
    ))
}

fn url_get_path(vm: &mut Vm, args: &[JValue]) -> R {
    let value = match payload(vm, args[0]) {
        Some(Native::URI(value)) => value.clone(),
        _ => return Err(npe(vm)),
    };
    if let Some(path) = value.strip_prefix("resource:") {
        return Ok(new_str(vm, path));
    }
    let after_scheme = value.split("://").last().unwrap_or(&value);
    let path = if let Some(rest) = after_scheme.strip_prefix("//") {
        rest.find('/').map(|i| &rest[i..]).unwrap_or("")
    } else {
        after_scheme
    };
    Ok(new_str(vm, path.split(['?', '#']).next().unwrap_or("")))
}

// wasm: ported from dexvm 0.2.1. Only `resource:` URLs from `Class.getResource`
// can be opened; network access goes through OkHttp.
fn url_open_stream(vm: &mut Vm, args: &[JValue]) -> R {
    let value = match payload(vm, args[0]) {
        Some(Native::URI(value)) => value.clone(),
        _ => return Err(npe(vm)),
    };
    let stream = match value.strip_prefix("resource:/") {
        Some(key) => resource_stream(vm, key)?,
        None => JValue::Null,
    };
    if stream.is_null() {
        return Err(ioe(vm, format!("cannot open {value}")));
    }
    Ok(stream)
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Ljava/net/URL;",
        "openStream",
        "()Ljava/io/InputStream;",
        true,
        url_open_stream
    ),
    ne!(
        "Ljava/net/URLEncoder;",
        "encode",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        false,
        url_encoder_encode
    ),
    ne!(
        "Ljava/net/URLEncoder;",
        "encode",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        url_encoder_encode_default
    ),
    ne!(
        "Ljava/net/URLDecoder;",
        "decode",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        false,
        url_decoder_decode
    ),
    ne!(
        "Ljava/net/URLDecoder;",
        "decode",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        url_decoder_decode_default
    ),
    ne!(
        "Ljava/net/URL;",
        "<init>",
        "(Ljava/lang/String;)V",
        true,
        url_init
    ),
    ne!(
        "Ljava/net/URL;",
        "getHost",
        "()Ljava/lang/String;",
        true,
        url_get_host
    ),
    ne!(
        "Ljava/net/URL;",
        "getPath",
        "()Ljava/lang/String;",
        true,
        url_get_path
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_encoding_round_trips_utf8() {
        let encoded = form_encode("a b+c/你好", "UTF-8");
        assert_eq!(encoded, "a+b%2Bc%2F%E4%BD%A0%E5%A5%BD");
        assert_eq!(form_decode(&encoded, "UTF-8"), "a b+c/你好");
    }
}
