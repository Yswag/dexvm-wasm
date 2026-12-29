//! wasm: `okhttp3.MultipartBody.Builder`. Parts are encoded as they are added;
//! `build()` returns an ordinary byte body with the boundary in its type.

use super::*;

const BUILDER: &str = "Lokhttp3/MultipartBody$Builder;";

fn builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    let boundary = match args.get(1) {
        Some(&given) if !given.is_null_ref() => jstr(vm, given)?,
        _ => random_uuid_string(),
    };
    vm.arena.objects[this as usize].native = Some(Native::MultipartBuilder {
        boundary,
        media_type: "multipart/mixed".into(),
        data: Vec::new(),
    });
    Ok(JValue::Null)
}

fn set_type(vm: &mut Vm, args: &[JValue]) -> R {
    let media = media_type_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    if !media.starts_with("multipart/") {
        return Err(iae(vm, format!("multipart != {media}")));
    }
    match payload_mut(vm, args[0]) {
        Some(Native::MultipartBuilder { media_type, .. }) => *media_type = media,
        _ => return Err(npe(vm)),
    }
    Ok(args[0])
}

/// OkHttp's `appendQuotedString`.
fn quoted(value: &str) -> String {
    let value = value
        .replace('\n', "%0A")
        .replace('\r', "%0D")
        .replace('"', "%22");
    format!("\"{value}\"")
}

fn add_part(vm: &mut Vm, builder: JValue, headers: &[(String, String)], content: &[u8]) -> R {
    let Some(Native::MultipartBuilder { boundary, data, .. }) = payload_mut(vm, builder) else {
        return Err(npe(vm));
    };
    data.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    for (name, value) in headers {
        data.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
    }
    data.extend_from_slice(b"\r\n");
    data.extend_from_slice(content);
    data.extend_from_slice(b"\r\n");
    Ok(builder)
}

fn disposition(name: &str, file: Option<&str>) -> (String, String) {
    let mut value = format!("form-data; name={}", quoted(name));
    if let Some(file) = file {
        value.push_str(&format!("; filename={}", quoted(file)));
    }
    ("Content-Disposition".into(), value)
}

fn add_form_data_part(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    let value = jstr(vm, args[2])?;
    add_part(vm, args[0], &[disposition(&name, None)], value.as_bytes())
}

fn add_body(vm: &mut Vm, builder: JValue, mut headers: Vec<(String, String)>, body: JValue) -> R {
    let (content, media_type) = body_parts(vm, Some(body))?;
    let content = content.ok_or_else(|| npe(vm))?;
    if let Some(media_type) = media_type {
        headers.push(("Content-Type".into(), media_type));
    }
    add_part(vm, builder, &headers, &content)
}

fn add_form_data_file(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    let file = if args[2].is_null_ref() {
        None
    } else {
        Some(jstr(vm, args[2])?)
    };
    let headers = vec![disposition(&name, file.as_deref())];
    add_body(vm, args[0], headers, args[3])
}

fn add_part_body(vm: &mut Vm, args: &[JValue]) -> R {
    add_body(vm, args[0], Vec::new(), args[1])
}

fn add_part_headers(vm: &mut Vm, args: &[JValue]) -> R {
    let headers = match payload(vm, args[1]) {
        Some(Native::Headers(headers)) => headers.clone(),
        _ => Vec::new(),
    };
    add_body(vm, args[0], headers, args[2])
}

fn build(vm: &mut Vm, args: &[JValue]) -> R {
    let (boundary, media_type, mut data) = match payload(vm, args[0]) {
        Some(Native::MultipartBuilder {
            boundary,
            media_type,
            data,
        }) => (boundary.clone(), media_type.clone(), data.clone()),
        _ => return Err(npe(vm)),
    };
    if data.is_empty() {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IllegalStateException;",
            "Multipart body must have at least one part.",
        )));
    }
    data.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    alloc(
        vm,
        "Lokhttp3/MultipartBody;",
        Native::RequestBody {
            data,
            content_type: Some(format!("{media_type}; boundary={boundary}")),
        },
    )
}

pub(crate) const MULTIPART_TABLE: &[NativeEntry] = &[
    ne!(BUILDER, "<init>", "()V", true, builder_init),
    ne!(BUILDER, "<init>", "(Ljava/lang/String;)V", true, builder_init),
    ne!(BUILDER, "<init>", "(Ljava/lang/String;ILkotlin/jvm/internal/DefaultConstructorMarker;)V", true, builder_init),
    ne!(BUILDER, "setType", "(Lokhttp3/MediaType;)Lokhttp3/MultipartBody$Builder;", true, set_type),
    ne!(BUILDER, "addFormDataPart", "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/MultipartBody$Builder;", true, add_form_data_part),
    ne!(BUILDER, "addFormDataPart", "(Ljava/lang/String;Ljava/lang/String;Lokhttp3/RequestBody;)Lokhttp3/MultipartBody$Builder;", true, add_form_data_file),
    ne!(BUILDER, "addPart", "(Lokhttp3/RequestBody;)Lokhttp3/MultipartBody$Builder;", true, add_part_body),
    ne!(BUILDER, "addPart", "(Lokhttp3/Headers;Lokhttp3/RequestBody;)Lokhttp3/MultipartBody$Builder;", true, add_part_headers),
    ne!(BUILDER, "build", "()Lokhttp3/MultipartBody;", true, build),
];
