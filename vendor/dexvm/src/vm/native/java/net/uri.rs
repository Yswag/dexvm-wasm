//! java.net.URI host shims.

use crate::vm::native::*;

fn init(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[1])?;
    vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::URI(value));
    Ok(JValue::Null)
}

/// The components of a URI, still percent-encoded.
struct UriParts<'a> {
    authority: Option<&'a str>,
    path: &'a str,
    query: Option<&'a str>,
    fragment: Option<&'a str>,
}

fn split_uri(uri: &str) -> UriParts<'_> {
    let (rest, fragment) = match uri.split_once('#') {
        Some((rest, fragment)) => (rest, Some(fragment)),
        None => (uri, None),
    };
    let (rest, query) = match rest.split_once('?') {
        Some((rest, query)) => (rest, Some(query)),
        None => (rest, None),
    };
    // A colon after the first slash belongs to the path, not to a scheme.
    let hierarchical = match rest.split_once(':') {
        Some((scheme, tail)) if !scheme.is_empty() && !scheme.contains('/') => tail,
        _ => rest,
    };
    let (authority, path) = match hierarchical.strip_prefix("//") {
        Some(tail) => {
            let end = tail.find('/').unwrap_or(tail.len());
            (Some(&tail[..end]), &tail[end..])
        }
        None => (None, hierarchical),
    };
    UriParts {
        authority,
        path,
        query,
        fragment,
    }
}

fn uri_host(uri: &str) -> Option<&str> {
    let authority = split_uri(uri).authority?;
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = match host_port.find(']') {
        Some(end) if host_port.starts_with('[') => &host_port[..=end],
        _ => host_port.split(':').next().unwrap_or(host_port),
    };
    (!host.is_empty()).then_some(host)
}

/// Decodes `%XX` escapes only; `+` is literal in a java.net.URI.
fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let hex = |i: usize| bytes.get(i).and_then(|b| (*b as char).to_digit(16));
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match (bytes[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn uri_of(vm: &mut Vm, uri: JValue) -> Result<String, NatErr> {
    match payload(vm, uri) {
        Some(Native::URI(value)) => Ok(value.clone()),
        _ => Err(npe(vm)),
    }
}

fn str_or_null(vm: &mut Vm, value: Option<String>) -> R {
    Ok(value.map_or(JValue::Null, |s| new_str(vm, &s)))
}

fn get_host(vm: &mut Vm, args: &[JValue]) -> R {
    let value = uri_of(vm, args[0])?;
    str_or_null(vm, uri_host(&value).map(str::to_string))
}

fn get_path(vm: &mut Vm, args: &[JValue]) -> R {
    let value = uri_of(vm, args[0])?;
    Ok(new_str(vm, &decode(split_uri(&value).path)))
}

fn get_query(vm: &mut Vm, args: &[JValue]) -> R {
    let value = uri_of(vm, args[0])?;
    str_or_null(vm, split_uri(&value).query.map(decode))
}

fn get_fragment(vm: &mut Vm, args: &[JValue]) -> R {
    let value = uri_of(vm, args[0])?;
    str_or_null(vm, split_uri(&value).fragment.map(decode))
}
fn to_ascii_string(vm: &mut Vm, args: &[JValue]) -> R {
    let value = match payload(vm, args[0]) {
        Some(Native::URI(value)) => value.clone(),
        _ => return Err(npe(vm)),
    };
    Ok(new_str(vm, &value))
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Ljava/net/URI;",
        "<init>",
        "(Ljava/lang/String;)V",
        true,
        init
    ),
    ne!(
        "Ljava/net/URI;",
        "getHost",
        "()Ljava/lang/String;",
        true,
        get_host
    ),
    ne!(
        "Ljava/net/URI;",
        "getPath",
        "()Ljava/lang/String;",
        true,
        get_path
    ),
    ne!(
        "Ljava/net/URI;",
        "getQuery",
        "()Ljava/lang/String;",
        true,
        get_query
    ),
    ne!(
        "Ljava/net/URI;",
        "getFragment",
        "()Ljava/lang/String;",
        true,
        get_fragment
    ),
    ne!(
        "Ljava/net/URI;",
        "toASCIIString",
        "()Ljava/lang/String;",
        true,
        to_ascii_string
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_uri_components() {
        let uri = "https://user@www.example.com:8080/a/b%20c?x=1&y=%E6%BC%AB#frag";
        let parts = split_uri(uri);
        assert_eq!(uri_host(uri), Some("www.example.com"));
        assert_eq!(decode(parts.path), "/a/b c");
        assert_eq!(parts.query.map(decode).as_deref(), Some("x=1&y=漫"));
        assert_eq!(parts.fragment, Some("frag"));

        assert_eq!(uri_host("https://example.com?x=1"), Some("example.com"));
        assert_eq!(split_uri("https://example.com").path, "");
        assert_eq!(uri_host("//cdn.example.com/a.jpg"), Some("cdn.example.com"));
    }

    #[test]
    fn relative_uri_has_no_host() {
        let parts = split_uri("/manga/a:b?p=1");
        assert_eq!(uri_host("/manga/a:b?p=1"), None);
        assert_eq!(parts.path, "/manga/a:b");
        assert_eq!(parts.query, Some("p=1"));
        assert_eq!(parts.fragment, None);
        assert_eq!(decode("100%+a%2"), "100%+a%2");
    }
}
