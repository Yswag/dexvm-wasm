//! wasm: `okhttp3.Cookie` and `CookieJar`. The app client's jar is the host's
//! cookie store (`Vm::cookie_store`).

use super::*;
use crate::vm::native::http_cache::{format_http_date, parse_http_date};
use crate::vm::object::CookieData;

const COOKIE: &str = "Lokhttp3/Cookie;";
const COMPANION: &str = "Lokhttp3/Cookie$Companion;";
const BUILDER: &str = "Lokhttp3/Cookie$Builder;";
const JAR: &str = "Lokhttp3/CookieJar;";

/// 9999-12-31T23:59:59.999Z, what OkHttp uses for session cookies.
const MAX_DATE: i64 = 253_402_300_799_999;

fn cookie(vm: &mut Vm, v: JValue) -> Result<&CookieData, NatErr> {
    let error = npe(vm);
    match payload(vm, v) {
        Some(Native::Cookie(data)) => Ok(data),
        _ => Err(error),
    }
}

fn cookie_alloc(vm: &mut Vm, data: CookieData) -> R {
    alloc(vm, COOKIE, Native::Cookie(Box::new(data)))
}

fn url_of(vm: &mut Vm, v: JValue) -> Result<String, NatErr> {
    match payload(vm, v) {
        Some(Native::HttpUrl(url)) => Ok(url.clone()),
        _ => Err(npe(vm)),
    }
}

fn domain_matches(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|rest| rest.ends_with('.') && host.parse::<std::net::IpAddr>().is_err())
}

fn parse(url: &str, value: &str) -> Option<CookieData> {
    let mut parts = value.split(';');
    let (name, content) = parts.next()?.split_once('=')?;
    let (name, content) = (name.trim(), content.trim());
    if name.is_empty() || name.chars().chain(content.chars()).any(char::is_control) {
        return None;
    }
    let mut out = CookieData {
        name: name.into(),
        value: content.into(),
        path: String::new(),
        ..CookieData::default()
    };
    let mut max_age = None;
    for part in parts {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "expires" => out.expires_at = parse_http_date(value).or(out.expires_at),
            "max-age" => max_age = value.parse::<i64>().ok().or(max_age),
            "domain" => out.domain = value.trim_start_matches('.').to_ascii_lowercase(),
            "path" => out.path = value.into(),
            "secure" => out.secure = true,
            "httponly" => out.http_only = true,
            _ => {}
        }
    }
    if let Some(seconds) = max_age {
        out.expires_at = Some(if seconds <= 0 {
            i64::MIN
        } else {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as i64);
            now.saturating_add(seconds.saturating_mul(1000)).min(MAX_DATE)
        });
    }
    let host = http_url_host_of(url);
    if out.domain.is_empty() {
        out.domain = host;
        out.host_only = true;
    } else if !domain_matches(&host, &out.domain)
        || (host != out.domain && top_private_domain(&out.domain).is_none())
    {
        return None;
    }
    if !out.path.starts_with('/') {
        let path = http_url_encoded_path_value(url);
        let end = path.rfind('/').filter(|&end| end > 0);
        out.path = end.map_or("/", |end| &path[..end]).into();
    }
    Some(out)
}

fn render(data: &CookieData) -> String {
    let mut out = format!("{}={}", data.name, data.value);
    match data.expires_at {
        Some(i64::MIN) => out.push_str("; max-age=0"),
        Some(at) => out.push_str(&format!("; expires={}", format_http_date(at))),
        None => {}
    }
    if !data.host_only {
        out.push_str(&format!("; domain={}", data.domain));
    }
    out.push_str(&format!("; path={}", data.path));
    if data.secure {
        out.push_str("; secure");
    }
    if data.http_only {
        out.push_str("; httponly");
    }
    out
}

pub(crate) fn cookie_companion_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let url = url_of(vm, args[1])?;
    let value = jstr(vm, args[2])?;
    match parse(&url, &value) {
        Some(data) => cookie_alloc(vm, data),
        None => Ok(JValue::Null),
    }
}

fn cookie_companion_parse_all(vm: &mut Vm, args: &[JValue]) -> R {
    let url = url_of(vm, args[1])?;
    let headers = match payload(vm, args[2]) {
        Some(Native::Headers(headers)) => headers.clone(),
        _ => return Err(npe(vm)),
    };
    let mut out = Vec::new();
    for (_, value) in headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("Set-Cookie")) {
        if let Some(data) = parse(&url, value) {
            out.push(cookie_alloc(vm, data)?);
        }
    }
    list_alloc(vm, out)
}

macro_rules! text_getters {
    ($($name:ident => $field:ident),* $(,)?) => {
        $(fn $name(vm: &mut Vm, args: &[JValue]) -> R {
            let text = cookie(vm, args[0])?.$field.clone();
            Ok(vm.alloc_string(&text))
        })*
    };
}
text_getters! {
    cookie_name => name,
    cookie_value => value,
    cookie_domain => domain,
    cookie_path => path,
}

macro_rules! flag_getters {
    ($($name:ident => $test:expr),* $(,)?) => {
        $(fn $name(vm: &mut Vm, args: &[JValue]) -> R {
            let test: fn(&CookieData) -> bool = $test;
            let on = test(cookie(vm, args[0])?);
            Ok(JValue::Int(i32::from(on)))
        })*
    };
}
flag_getters! {
    cookie_host_only => |c| c.host_only,
    cookie_secure => |c| c.secure,
    cookie_http_only => |c| c.http_only,
    cookie_persistent => |c| c.expires_at.is_some(),
}

fn cookie_expires_at(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Long(cookie(vm, args[0])?.expires_at.unwrap_or(MAX_DATE)))
}

fn cookie_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let text = render(cookie(vm, args[0])?);
    Ok(vm.alloc_string(&text))
}

fn cookie_matches(vm: &mut Vm, args: &[JValue]) -> R {
    let url = url_of(vm, args[1])?;
    let host = http_url_host_of(&url);
    let path = http_url_encoded_path_value(&url).to_string();
    let data = cookie(vm, args[0])?;
    let domain = if data.host_only {
        host == data.domain
    } else {
        domain_matches(&host, &data.domain)
    };
    let in_path = path.strip_prefix(data.path.as_str()).is_some_and(|rest| {
        rest.is_empty() || data.path.ends_with('/') || rest.starts_with('/')
    });
    let matches = domain && in_path && (!data.secure || url.starts_with("https:"));
    Ok(JValue::Int(i32::from(matches)))
}

fn builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::Cookie(Box::default()));
    Ok(JValue::Null)
}

fn builder(vm: &mut Vm, v: JValue) -> Result<&mut CookieData, NatErr> {
    let error = npe(vm);
    match payload_mut(vm, v) {
        Some(Native::Cookie(data)) => Ok(data),
        _ => Err(error),
    }
}

fn builder_name(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    if name.trim() != name {
        return Err(iae(vm, "name is not trimmed"));
    }
    builder(vm, args[0])?.name = name;
    Ok(args[0])
}

fn builder_value(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[1])?;
    if value.trim() != value {
        return Err(iae(vm, "value is not trimmed"));
    }
    builder(vm, args[0])?.value = value;
    Ok(args[0])
}

fn set_domain(vm: &mut Vm, args: &[JValue], host_only: bool) -> R {
    let domain = jstr(vm, args[1])?.to_ascii_lowercase();
    let data = builder(vm, args[0])?;
    data.domain = domain;
    data.host_only = host_only;
    Ok(args[0])
}

fn builder_domain(vm: &mut Vm, args: &[JValue]) -> R {
    set_domain(vm, args, false)
}

fn builder_host_only_domain(vm: &mut Vm, args: &[JValue]) -> R {
    set_domain(vm, args, true)
}

fn builder_path(vm: &mut Vm, args: &[JValue]) -> R {
    let path = jstr(vm, args[1])?;
    if !path.starts_with('/') {
        return Err(iae(vm, "path must start with '/'"));
    }
    builder(vm, args[0])?.path = path;
    Ok(args[0])
}

fn builder_expires_at(vm: &mut Vm, args: &[JValue]) -> R {
    let at = long_of(vm, args[1]);
    builder(vm, args[0])?.expires_at = Some(if at <= 0 { i64::MIN } else { at.min(MAX_DATE) });
    Ok(args[0])
}

fn builder_secure(vm: &mut Vm, args: &[JValue]) -> R {
    builder(vm, args[0])?.secure = true;
    Ok(args[0])
}

fn builder_http_only(vm: &mut Vm, args: &[JValue]) -> R {
    builder(vm, args[0])?.http_only = true;
    Ok(args[0])
}

fn builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let data = builder(vm, args[0])?.clone();
    cookie_alloc(vm, data)
}

/// `CookieJar.NO_COOKIES`; the app's jar is `Native::Opaque`.
pub fn lazy_cookie_jar(vm: &mut Vm) -> JValue {
    alloc(vm, JAR, Native::List(Vec::new())).unwrap_or(JValue::Null)
}

fn jar_store(vm: &Vm, jar: JValue) -> Option<crate::vm::native::keiyoushi::CookieStore> {
    match payload(vm, jar) {
        Some(Native::Opaque) => vm.cookie_store.clone(),
        _ => None,
    }
}

fn jar_load(vm: &mut Vm, args: &[JValue]) -> R {
    let url = url_of(vm, args[1])?;
    let mut out = Vec::new();
    if let Some(store) = jar_store(vm, args[0]) {
        for (name, value) in (store.load)(&url) {
            let data = CookieData {
                name,
                value,
                domain: http_url_host_of(&url),
                host_only: true,
                ..CookieData::default()
            };
            out.push(cookie_alloc(vm, data)?);
        }
    }
    list_alloc(vm, out)
}

fn jar_save(vm: &mut Vm, args: &[JValue]) -> R {
    let url = url_of(vm, args[1])?;
    if let Some(store) = jar_store(vm, args[0]) {
        for item in coll_elems(vm, args[2])? {
            let text = render(cookie(vm, item)?);
            (store.save)(&url, &text);
        }
    }
    Ok(JValue::Null)
}

pub(crate) const COOKIE_TABLE: &[NativeEntry] = &[
    ne!(COMPANION, "parse", "(Lokhttp3/HttpUrl;Ljava/lang/String;)Lokhttp3/Cookie;", true, cookie_companion_parse),
    ne!(COMPANION, "parseAll", "(Lokhttp3/HttpUrl;Lokhttp3/Headers;)Ljava/util/List;", true, cookie_companion_parse_all),
    ne!(COOKIE, "name", "()Ljava/lang/String;", true, cookie_name),
    ne!(COOKIE, "value", "()Ljava/lang/String;", true, cookie_value),
    ne!(COOKIE, "domain", "()Ljava/lang/String;", true, cookie_domain),
    ne!(COOKIE, "path", "()Ljava/lang/String;", true, cookie_path),
    ne!(COOKIE, "hostOnly", "()Z", true, cookie_host_only),
    ne!(COOKIE, "secure", "()Z", true, cookie_secure),
    ne!(COOKIE, "httpOnly", "()Z", true, cookie_http_only),
    ne!(COOKIE, "persistent", "()Z", true, cookie_persistent),
    ne!(COOKIE, "expiresAt", "()J", true, cookie_expires_at),
    ne!(COOKIE, "toString", "()Ljava/lang/String;", true, cookie_to_string),
    ne!(COOKIE, "matches", "(Lokhttp3/HttpUrl;)Z", true, cookie_matches),
    ne!(BUILDER, "<init>", "()V", true, builder_init),
    ne!(BUILDER, "name", "(Ljava/lang/String;)Lokhttp3/Cookie$Builder;", true, builder_name),
    ne!(BUILDER, "value", "(Ljava/lang/String;)Lokhttp3/Cookie$Builder;", true, builder_value),
    ne!(BUILDER, "domain", "(Ljava/lang/String;)Lokhttp3/Cookie$Builder;", true, builder_domain),
    ne!(BUILDER, "hostOnlyDomain", "(Ljava/lang/String;)Lokhttp3/Cookie$Builder;", true, builder_host_only_domain),
    ne!(BUILDER, "path", "(Ljava/lang/String;)Lokhttp3/Cookie$Builder;", true, builder_path),
    ne!(BUILDER, "expiresAt", "(J)Lokhttp3/Cookie$Builder;", true, builder_expires_at),
    ne!(BUILDER, "secure", "()Lokhttp3/Cookie$Builder;", true, builder_secure),
    ne!(BUILDER, "httpOnly", "()Lokhttp3/Cookie$Builder;", true, builder_http_only),
    ne!(BUILDER, "build", "()Lokhttp3/Cookie;", true, builder_build),
    ne!(JAR, "loadForRequest", "(Lokhttp3/HttpUrl;)Ljava/util/List;", true, jar_load),
    ne!(JAR, "saveFromResponse", "(Lokhttp3/HttpUrl;Ljava/util/List;)V", true, jar_save),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_like_okhttp() {
        let url = "https://www.example.com/a/b/c";
        let plain = parse(url, "sid = 1 ").unwrap();
        assert_eq!(render(&plain), "sid=1; path=/a/b");
        assert!(plain.host_only && plain.domain == "www.example.com");
        let full = "a=b; Domain=.example.com; Path=/; Secure; HttpOnly; Expires=Sun, 06 Nov 1994 08:49:37 GMT";
        assert_eq!(
            render(&parse(url, full).unwrap()),
            "a=b; expires=Sun, 06 Nov 1994 08:49:37 GMT; domain=example.com; path=/; secure; httponly"
        );
        assert_eq!(render(&parse(url, "a=b; max-age=0; path=/").unwrap()), "a=b; max-age=0; path=/");
        assert!(parse(url, "a=b; domain=other.com").is_none());
        assert!(parse(url, "a=b; domain=com").is_none());
        assert!(parse(url, "novalue").is_none());
    }
}
