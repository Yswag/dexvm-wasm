//! Shared, in-wasm cookie jar.
//!
//! `host.http` and `android.webkit.CookieManager` must see the same store:
//! extensions (and the host's WebView challenge flow) set cookies through
//! CookieManager, and the next HTTP request has to send them. Keeping the jar
//! bridge-side needs no extra wasm import — the host can seed/read it through
//! the `cookies` op.
//!
//! Cookies are stored individually (name, domain, host-only flag, path, secure,
//! expiry) in insertion order. Ports are always stripped (cookies are
//! port-independent per RFC 6265).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv6Addr};
use std::time::{SystemTime, UNIX_EPOCH};

struct Cookie {
    name: String,
    value: String,
    /// Lowercased domain without leading dot.
    domain: String,
    host_only: bool,
    path: String,
    secure: bool,
    http_only: bool,
    /// Unix epoch seconds, or None for a session cookie.
    expires: Option<i64>,
}

thread_local! {
    static JAR: RefCell<Vec<Cookie>> = const { RefCell::new(Vec::new()) };
}

fn now_secs() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(_) => 0,
    }
}

fn is_ip_address(host: &str) -> bool {
    if host.parse::<IpAddr>().is_ok() {
        return true;
    }
    if let Some(inner) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return inner.parse::<Ipv6Addr>().is_ok();
    }
    false
}

fn strip_port(authority: &str) -> &str {
    let hostport = authority.rsplit('@').next().unwrap_or(authority);
    if hostport.starts_with('[') {
        if let Some(end) = hostport.find(']') {
            return &hostport[..=end];
        }
        return hostport;
    }
    // Single ':' means host:port; multiple ':' means a bare IPv6 address.
    if hostport.bytes().filter(|&b| b == b':').count() == 1 {
        hostport.split(':').next().unwrap_or(hostport)
    } else {
        hostport
    }
}

/// Lowercased host (without port) of an absolute URL, or "" when it cannot be parsed.
pub fn host_of(url: &str) -> String {
    let Some((_, rest)) = url.split_once("://") else {
        return String::new();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    strip_port(authority).to_ascii_lowercase()
}

fn url_path(url: &str) -> &str {
    let Some((_, rest)) = url.split_once("://") else {
        return "/";
    };
    let Some(start) = rest.find(['/', '?', '#']) else {
        return "/";
    };
    let tail = &rest[start..];
    let end = tail.find(['?', '#']).unwrap_or(tail.len());
    let path = &tail[..end];
    if path.starts_with('/') {
        path
    } else {
        "/"
    }
}

fn url_is_https(url: &str) -> bool {
    match url.split_once("://") {
        Some((scheme, _)) => scheme.eq_ignore_ascii_case("https"),
        None => false,
    }
}

/// RFC 6265 §5.1.4 default-path of a request URL.
fn default_path(url: &str) -> String {
    let path = url_path(url);
    if !path.starts_with('/') {
        return "/".to_string();
    }
    match path.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(idx) => path[..idx].to_string(),
    }
}

/// RFC 6265 §5.1.4 path-match.
fn path_matches(request_path: &str, cookie_path: &str) -> bool {
    if request_path == cookie_path {
        return true;
    }
    if !request_path.starts_with(cookie_path) {
        return false;
    }
    if cookie_path.ends_with('/') {
        return true;
    }
    request_path.as_bytes().get(cookie_path.len()) == Some(&b'/')
}

/// Rejects public suffixes (single labels, and common two-level ccTLD suffixes).
fn is_public_suffix(domain: &str) -> bool {
    let domain = domain.trim_start_matches('.').trim_end_matches('.');
    if domain.is_empty() {
        return true;
    }
    let labels: Vec<&str> = domain.split('.').collect();
    if labels.len() == 1 {
        return true;
    }
    if labels.len() == 2 {
        let sld = labels[0];
        let tld = labels[1];
        if tld.len() == 2 {
            return matches!(
                sld,
                "co" | "com" | "org" | "net" | "gov" | "edu" | "ac" | "or" | "ne" | "go" | "mil"
            );
        }
    }
    false
}

/// Normalizes a URL or host/domain string into a jar key (without port).
///
/// - Full URLs (`https://host:port/...`) become host-only keys (`"host"`).
/// - Bare strings starting with `'.'` (e.g. `".example.com"` or `".example.com:8443"`)
///   become domain-scoped keys (`".example.com"`).
/// - Bare hosts (e.g. `"127.0.0.1:52987"` or `"www.example.com"`) become host-only
///   keys (`"127.0.0.1"`, `"www.example.com"`).
fn domain_key(url_or_host: &str) -> String {
    let trimmed = url_or_host.trim();
    if trimmed.contains("://") {
        return host_of(trimmed);
    }
    let is_domain = trimmed.starts_with('.');
    let rest = trimmed.trim_start_matches('.');
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = strip_port(authority).to_ascii_lowercase();
    if host.is_empty() {
        return String::new();
    }
    if is_domain {
        format!(".{host}")
    } else {
        host
    }
}

/// RFC 6265 §5.1.3 domain-match: `domain` (lowercased, no leading dot) matches
/// `host` (lowercased, no port) iff they are identical, or `host` is a non-IP
/// subdomain ending with `".{domain}"`.
fn domain_matches(host: &str, domain: &str) -> bool {
    if host.is_empty() || domain.is_empty() {
        return false;
    }
    if host == domain {
        return true;
    }
    if is_ip_address(host) {
        return false;
    }
    host.len() > domain.len()
        && host.ends_with(domain)
        && host.as_bytes()[host.len() - domain.len() - 1] == b'.'
}

fn is_expired(cookie: &Cookie, now: i64) -> bool {
    cookie.expires.map(|e| e <= now).unwrap_or(false)
}

fn purge_expired(jar: &mut Vec<Cookie>, now: i64) {
    jar.retain(|c| !is_expired(c, now));
}

fn upsert_cookie(jar: &mut Vec<Cookie>, cookie: Cookie) {
    if let Some(existing) = jar
        .iter_mut()
        .find(|c| c.name == cookie.name && c.domain == cookie.domain && c.path == cookie.path)
    {
        existing.value = cookie.value;
        existing.host_only = cookie.host_only;
        existing.secure = cookie.secure;
        existing.http_only = cookie.http_only;
        existing.expires = cookie.expires;
        return;
    }
    jar.push(cookie);
}

fn remove_cookie(jar: &mut Vec<Cookie>, name: &str, domain: &str, path: &str) {
    jar.retain(|c| !(c.name == name && c.domain == domain && c.path == path));
}

/// All `(name, value)` pairs in the jar that match `url`'s host, path and
/// scheme, more specific paths first, preserving insertion order on ties.
pub fn cookie_pairs_for(url: &str) -> Vec<(String, String)> {
    let host = host_of(url);
    if host.is_empty() {
        return Vec::new();
    }
    let path = url_path(url);
    let https = url_is_https(url);
    let now = now_secs();
    JAR.with(|jar| {
        let mut jar = jar.borrow_mut();
        purge_expired(&mut jar, now);
        let mut matched: Vec<&Cookie> = jar
            .iter()
            .filter(|c| {
                if c.secure && !https {
                    return false;
                }
                let host_ok = if c.host_only {
                    c.domain == host
                } else {
                    domain_matches(&host, &c.domain)
                };
                host_ok && path_matches(path, c.path.as_str())
            })
            .collect();
        // Stable sort keeps insertion order among equal-length paths.
        matched.sort_by(|a, b| b.path.len().cmp(&a.path.len()));
        let mut out = Vec::with_capacity(matched.len());
        for c in matched {
            out.push((c.name.clone(), c.value.clone()));
        }
        out
    })
}

/// `a=b; c=d` for the URL's host, or None when the jar has nothing matching.
pub fn cookie_header(url: &str) -> Option<String> {
    let pairs = cookie_pairs_for(url);
    if pairs.is_empty() {
        return None;
    }
    Some(
        pairs
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; "),
    )
}

/// Merges matching jar cookies into an existing `Cookie` header value.
///
/// Preserves all pairs already present in `existing` and appends any matching
/// jar cookies whose name is not already present. Returns `None` if no jar
/// cookies match `url`.
pub fn merge_cookie_header(existing: &str, url: &str) -> Option<String> {
    let jar_pairs = cookie_pairs_for(url);
    if jar_pairs.is_empty() {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    let mut existing_names: Vec<String> = Vec::new();
    for raw in existing.split(';') {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((name, _)) = trimmed.split_once('=') {
            existing_names.push(name.trim().to_string());
        }
        parts.push(trimmed.to_string());
    }
    for (k, v) in jar_pairs {
        if !existing_names.iter().any(|n| n == &k) {
            parts.push(format!("{k}={v}"));
        }
    }
    Some(parts.join("; "))
}

struct CookieAttrs {
    domain: Option<String>,
    path: Option<String>,
    secure: bool,
    http_only: bool,
    max_age: Option<i64>,
    expires: Option<i64>,
}

fn parse_attrs(attrs: &[&str]) -> CookieAttrs {
    let mut domain = None;
    let mut path = None;
    let mut secure = false;
    let mut http_only = false;
    let mut max_age = None;
    let mut expires = None;
    for attr in attrs {
        let attr = attr.trim();
        if attr.is_empty() {
            continue;
        }
        let (k, v) = match attr.split_once('=') {
            Some((k, v)) => (k.trim(), Some(v.trim())),
            None => (attr, None),
        };
        if k.eq_ignore_ascii_case("domain") {
            if let Some(v) = v {
                let cleaned = strip_port(v.trim_start_matches('.'))
                    .trim_end_matches('.')
                    .to_ascii_lowercase();
                if !cleaned.is_empty() {
                    domain = Some(cleaned);
                }
            }
        } else if k.eq_ignore_ascii_case("path") {
            if let Some(v) = v {
                if v.starts_with('/') {
                    path = Some(v.to_string());
                }
            }
        } else if k.eq_ignore_ascii_case("secure") {
            secure = true;
        } else if k.eq_ignore_ascii_case("httponly") {
            http_only = true;
        } else if k.eq_ignore_ascii_case("max-age") {
            if let Some(v) = v {
                if let Ok(secs) = v.parse::<i64>() {
                    max_age = Some(secs);
                }
            }
        } else if k.eq_ignore_ascii_case("expires") {
            if let Some(v) = v {
                if let Some(ts) = parse_http_date(v) {
                    expires = Some(ts);
                }
            }
        }
    }
    CookieAttrs {
        domain,
        path,
        secure,
        http_only,
        max_age,
        expires,
    }
}

fn parse_hms(s: &str) -> Option<(u32, u32, u32)> {
    let mut it = s.split(':');
    let h = it.next()?.parse::<u32>().ok()?;
    let m = it.next()?.parse::<u32>().ok()?;
    let sec = it.next()?.parse::<u32>().ok()?;
    if it.next().is_some() || h > 23 || m > 59 || sec > 60 {
        return None;
    }
    Some((h, m, sec))
}

fn parse_month(s: &str) -> Option<u32> {
    let lower = s.to_ascii_lowercase();
    let key: String = lower.chars().take(3).collect();
    match key.as_str() {
        "jan" => Some(1),
        "feb" => Some(2),
        "mar" => Some(3),
        "apr" => Some(4),
        "may" => Some(5),
        "jun" => Some(6),
        "jul" => Some(7),
        "aug" => Some(8),
        "sep" => Some(9),
        "oct" => Some(10),
        "nov" => Some(11),
        "dec" => Some(12),
        _ => None,
    }
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((m as i64) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + (d as i64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Parses RFC 1123 / RFC 850 / asctime-ish HTTP dates into Unix epoch seconds.
fn parse_http_date(s: &str) -> Option<i64> {
    let cleaned = s.trim().replace(',', " ").replace('-', " ");
    let tokens: Vec<&str> = cleaned.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }

    let mut time_idx = None;
    let mut hms = (0u32, 0u32, 0u32);
    for (i, t) in tokens.iter().enumerate() {
        if t.contains(':') {
            if let Some(parsed) = parse_hms(t) {
                time_idx = Some(i);
                hms = parsed;
                break;
            }
        }
    }
    let time_idx = time_idx?;

    let (month_idx, month) = tokens
        .iter()
        .enumerate()
        .find_map(|(i, t)| parse_month(t).map(|m| (i, m)))?;

    let mut day_idx = None;
    let mut day = 0u32;
    if month_idx > 0 {
        if let Ok(d) = tokens[month_idx - 1].parse::<u32>() {
            if (1..=31).contains(&d) {
                day = d;
                day_idx = Some(month_idx - 1);
            }
        }
    }
    if day_idx.is_none() && month_idx + 1 < tokens.len() {
        if let Ok(d) = tokens[month_idx + 1].parse::<u32>() {
            if (1..=31).contains(&d) {
                day = d;
                day_idx = Some(month_idx + 1);
            }
        }
    }
    let day_idx = day_idx?;

    let mut year = None;
    for (i, t) in tokens.iter().enumerate() {
        if i == time_idx || i == month_idx || i == day_idx {
            continue;
        }
        if !t.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(n) = t.parse::<i64>() else {
            continue;
        };
        if t.len() >= 4 {
            if n >= 1601 {
                year = Some(n);
                break;
            }
        } else if t.len() <= 2 {
            year = Some(if n >= 70 { 1900 + n } else { 2000 + n });
            break;
        }
    }
    let year = year?;

    let days = days_from_civil(year, month, day);
    Some(days * 86400 + (hms.0 as i64) * 3600 + (hms.1 as i64) * 60 + hms.2 as i64)
}

/// Stores one `Set-Cookie` header value, honouring RFC 6265 scoping, paths,
/// `Secure`, `Max-Age` and `Expires`.
pub fn store_set_cookie(request_url: &str, set_cookie: &str) {
    let mut parts = set_cookie.split(';');
    let Some(pair) = parts.next() else { return };
    let Some((name, value)) = pair.split_once('=') else {
        return;
    };
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    let value = value.trim().to_string();
    let attrs: Vec<&str> = parts.collect();
    let CookieAttrs {
        domain,
        path,
        secure,
        http_only,
        max_age,
        expires,
    } = parse_attrs(&attrs);

    let req_host = host_of(request_url);
    if req_host.is_empty() {
        return;
    }
    let (domain, host_only) = match domain {
        Some(dom) => {
            // RFC 6265 §5.3 step 6: ignore cookies whose Domain does not domain-match request host.
            if !domain_matches(&req_host, &dom) {
                return;
            }
            if is_public_suffix(&dom) {
                if dom == req_host {
                    (req_host.clone(), true)
                } else {
                    return;
                }
            } else if is_ip_address(&req_host) && dom == req_host {
                // IP addresses have no subdomains; keep them host-only.
                (req_host.clone(), true)
            } else {
                (dom, false)
            }
        }
        None => (req_host.clone(), true),
    };
    let path = path.unwrap_or_else(|| default_path(request_url));

    let now = now_secs();
    let (expired, expires_at) = match max_age {
        Some(secs) if secs <= 0 => (true, None),
        Some(secs) => (false, Some(now.saturating_add(secs))),
        None => match expires {
            Some(ts) if ts <= now => (true, Some(ts)),
            Some(ts) => (false, Some(ts)),
            None => (false, None),
        },
    };

    JAR.with(|jar| {
        let mut jar = jar.borrow_mut();
        purge_expired(&mut jar, now);
        if expired {
            remove_cookie(&mut jar, name, &domain, &path);
            return;
        }
        upsert_cookie(
            &mut jar,
            Cookie {
                name: name.to_string(),
                value,
                domain,
                host_only,
                path,
                secure,
                http_only,
                expires: expires_at,
            },
        );
    });
}

/// `CookieManager.setCookie(url, "name=value; Path=/; ...")`.
pub fn set_cookie(url: &str, value: &str) {
    store_set_cookie(url, value);
}

pub fn set_cookie_pair(host: &str, name: &str, value: &str) {
    let key = domain_key(host);
    if key.is_empty() || name.is_empty() {
        return;
    }
    let (domain, host_only) = match key.strip_prefix('.') {
        Some(domain) => (domain.to_string(), false),
        None => (key.clone(), true),
    };
    let now = now_secs();
    JAR.with(|jar| {
        let mut jar = jar.borrow_mut();
        purge_expired(&mut jar, now);
        upsert_cookie(
            &mut jar,
            Cookie {
                name: name.to_string(),
                value: value.to_string(),
                domain,
                host_only,
                path: "/".to_string(),
                secure: false,
                http_only: false,
                expires: None,
            },
        );
    });
}

pub fn clear() {
    JAR.with(|jar| jar.borrow_mut().clear());
}

pub fn export() -> serde_json::Value {
    let now = now_secs();
    JAR.with(|jar| {
        let mut jar = jar.borrow_mut();
        purge_expired(&mut jar, now);
        let mut hosts: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for c in jar.iter() {
            let key = if c.host_only {
                c.domain.clone()
            } else {
                format!(".{}", c.domain)
            };
            hosts
                .entry(key)
                .or_default()
                .insert(c.name.clone(), c.value.clone());
        }
        let mut out = serde_json::Map::new();
        for (host, values) in hosts {
            let mut obj = serde_json::Map::new();
            for (k, v) in values {
                obj.insert(k, serde_json::Value::String(v));
            }
            out.insert(host, serde_json::Value::Object(obj));
        }
        serde_json::Value::Object(out)
    })
}

/// Detailed export preserving every RFC 6265 attribute so a serialized jar
/// can be restored exactly after a worker recycle.
pub fn export_detailed() -> Vec<serde_json::Value> {
    let now = now_secs();
    JAR.with(|jar| {
        let mut jar = jar.borrow_mut();
        purge_expired(&mut jar, now);
        jar
            .iter()
            .map(|c| {
                serde_json::json!({
                    "name": c.name,
                    "value": c.value,
                    "domain": c.domain,
                    "hostOnly": c.host_only,
                    "path": c.path,
                    "secure": c.secure,
                    "httpOnly": c.http_only,
                    "expires": c.expires,
                })
            })
            .collect()
    })
}

fn same_cookie(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    ["name", "domain", "hostOnly", "path"]
        .iter()
        .all(|key| a[*key] == b[*key])
}

/// The detailed entries that turn one export into another. Deletions come
/// first, as the old entry with an empty value and `expires: 0`.
pub fn changes(before: &[serde_json::Value], after: &[serde_json::Value]) -> Vec<serde_json::Value> {
    let deleted = before
        .iter()
        .filter(|old| !after.iter().any(|new| same_cookie(old, new)))
        .map(|old| {
            let mut entry = old.clone();
            entry["value"] = "".into();
            entry["expires"] = 0.into();
            entry
        });
    let written = after.iter().filter(|new| !before.contains(new)).cloned();
    deleted.chain(written).collect()
}

/// Applies [`changes`] to an export.
pub fn apply_changes(jar: &mut Vec<serde_json::Value>, changes: &[serde_json::Value]) {
    for change in changes {
        jar.retain(|cookie| !same_cookie(cookie, change));
        if change["expires"] != 0 {
            jar.push(change.clone());
        }
    }
}

fn import_detailed_entry(entry: &serde_json::Value) {
    let Some(obj) = entry.as_object() else {
        return;
    };
    let Some(name) = obj.get("name").and_then(|v| v.as_str()) else {
        return;
    };
    let Some(raw_domain) = obj.get("domain").and_then(|v| v.as_str()) else {
        return;
    };
    if name.is_empty() {
        return;
    }
    let domain = raw_domain
        .trim()
        .trim_start_matches('.')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if domain.is_empty() {
        return;
    }
    let host_only = obj
        .get("hostOnly")
        .and_then(|v| v.as_bool())
        .unwrap_or_else(|| !raw_domain.trim().starts_with('.'));
    let path = obj
        .get("path")
        .and_then(|v| v.as_str())
        .filter(|p| p.starts_with('/'))
        .unwrap_or("/")
        .to_string();
    let secure = obj
        .get("secure")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let http_only = obj
        .get("httpOnly")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let expires = match obj.get("expires") {
        Some(serde_json::Value::Number(n)) => n.as_i64(),
        _ => None,
    };
    let value = obj
        .get("value")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let now = now_secs();
    if expires.is_some_and(|e| e <= now) {
        // An expired entry is how a deletion is written.
        JAR.with(|jar| {
            jar.borrow_mut().retain(|c| {
                c.name != name
                    || c.domain != domain
                    || c.path != path
                    || c.host_only != host_only
            })
        });
        return;
    }
    JAR.with(|jar| {
        let mut jar = jar.borrow_mut();
        purge_expired(&mut jar, now);
        upsert_cookie(
            &mut jar,
            Cookie {
                name: name.to_string(),
                value,
                domain,
                host_only,
                path,
                secure,
                http_only,
                expires,
            },
        );
    });
}

fn import_detailed_array(values: &[serde_json::Value]) {
    for entry in values {
        import_detailed_entry(entry);
    }
}

pub fn import(value: &serde_json::Value) {
    match value {
        serde_json::Value::Array(items) => {
            import_detailed_array(items);
        }
        serde_json::Value::Object(map) => {
            for key in ["cookies", "detailed", "items"] {
                if let Some(items) = map.get(key).and_then(|v| v.as_array()) {
                    import_detailed_array(items);
                    return;
                }
            }
            if map.contains_key("name") && map.contains_key("domain") {
                import_detailed_entry(value);
                return;
            }
            for (host, values) in map {
                let Some(values) = values.as_object() else {
                    continue;
                };
                for (name, value) in values {
                    if let Some(value) = value.as_str() {
                        set_cookie_pair(host, name, value);
                    }
                }
            }
        }
        _ => {}
    }
}
