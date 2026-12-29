//! wasm: in-memory `okhttp3.Cache`: `CacheControl`, the freshness rules of
//! `CacheStrategy`, and an LRU store that lives as long as the VM.
//!
//! Differences from OkHttp, both deliberate: only `200` answers to `GET` are
//! stored, and a response without `max-age`/`Expires` is always revalidated
//! (OkHttp guesses a lifetime from `Last-Modified`).

use super::java::civil;
use std::collections::HashMap;

pub(crate) type HeaderList = Vec<(String, String)>;

/// Upper bound for everything stored in one VM.
pub(crate) const MAX_BYTES: usize = 8 * 1024 * 1024;

/// Directory of the app client's cache (Mihon's `NetworkHelper`).
pub(crate) const APP_CACHE_DIR: &str = "network_cache";

pub(crate) fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .rev()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn header_values(headers: &[(String, String)], name: &str) -> Vec<String> {
    headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
        .collect()
}

/// okhttp3.CacheControl; `-1` means "not set".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheControl {
    pub no_cache: bool,
    pub no_store: bool,
    pub max_age: i32,
    pub s_max_age: i32,
    pub is_private: bool,
    pub is_public: bool,
    pub must_revalidate: bool,
    pub max_stale: i32,
    pub min_fresh: i32,
    pub only_if_cached: bool,
    pub no_transform: bool,
    pub immutable: bool,
    /// The header this was parsed from, returned as is by `toString()`.
    pub header_value: Option<String>,
}

impl Default for CacheControl {
    fn default() -> Self {
        CacheControl {
            no_cache: false,
            no_store: false,
            max_age: -1,
            s_max_age: -1,
            is_private: false,
            is_public: false,
            must_revalidate: false,
            max_stale: -1,
            min_fresh: -1,
            only_if_cached: false,
            no_transform: false,
            immutable: false,
            header_value: None,
        }
    }
}

/// OkHttp's `String.toNonNegativeInt`.
fn non_negative_int(value: Option<&str>, default: i32) -> i32 {
    match value.map(str::trim).and_then(|v| v.parse::<i64>().ok()) {
        Some(n) if n > i64::from(i32::MAX) => i32::MAX,
        Some(n) if n < 0 => 0,
        Some(n) => n as i32,
        None => default,
    }
}

/// Splits `a, b="x, y"; c` at `,`/`;` outside quotes into name/value pairs.
fn directives(value: &str) -> Vec<(String, Option<String>)> {
    let mut parts = vec![String::new()];
    let mut quoted = false;
    for c in value.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                parts.last_mut().expect("part").push(c);
            }
            ',' | ';' if !quoted => parts.push(String::new()),
            _ => parts.last_mut().expect("part").push(c),
        }
    }
    parts
        .iter()
        .map(|part| match part.split_once('=') {
            Some((name, value)) => (
                name.trim().to_ascii_lowercase(),
                Some(value.trim().trim_matches('"').to_string()),
            ),
            None => (part.trim().to_ascii_lowercase(), None),
        })
        .filter(|(name, _)| !name.is_empty())
        .collect()
}

impl CacheControl {
    pub fn parse(headers: &[(String, String)]) -> Self {
        let mut out = CacheControl::default();
        let mut sources = 0;
        let mut from_header = None;
        for (name, value) in headers {
            if name.eq_ignore_ascii_case("Cache-Control") {
                from_header = Some(value.clone());
            } else if !name.eq_ignore_ascii_case("Pragma") {
                continue;
            } else {
                // `Pragma` cannot be represented by one Cache-Control header.
                sources += 1;
            }
            sources += 1;
            for (directive, argument) in directives(value) {
                let argument = argument.as_deref();
                match directive.as_str() {
                    "no-cache" => out.no_cache = true,
                    "no-store" => out.no_store = true,
                    "max-age" => out.max_age = non_negative_int(argument, -1),
                    "s-maxage" => out.s_max_age = non_negative_int(argument, -1),
                    "private" => out.is_private = true,
                    "public" => out.is_public = true,
                    "must-revalidate" => out.must_revalidate = true,
                    "max-stale" => out.max_stale = non_negative_int(argument, i32::MAX),
                    "min-fresh" => out.min_fresh = non_negative_int(argument, -1),
                    "only-if-cached" => out.only_if_cached = true,
                    "no-transform" => out.no_transform = true,
                    "immutable" => out.immutable = true,
                    _ => {}
                }
            }
        }
        if sources == 1 {
            out.header_value = from_header;
        }
        out
    }
}

impl std::fmt::Display for CacheControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(value) = &self.header_value {
            return f.write_str(value);
        }
        let mut parts: Vec<String> = Vec::new();
        let mut flag = |on: bool, text: &str| {
            if on {
                parts.push(text.to_string());
            }
        };
        flag(self.no_cache, "no-cache");
        flag(self.no_store, "no-store");
        flag(self.max_age != -1, &format!("max-age={}", self.max_age));
        flag(self.s_max_age != -1, &format!("s-maxage={}", self.s_max_age));
        flag(self.is_private, "private");
        flag(self.is_public, "public");
        flag(self.must_revalidate, "must-revalidate");
        flag(self.max_stale != -1, &format!("max-stale={}", self.max_stale));
        flag(self.min_fresh != -1, &format!("min-fresh={}", self.min_fresh));
        flag(self.only_if_cached, "only-if-cached");
        flag(self.no_transform, "no-transform");
        flag(self.immutable, "immutable");
        f.write_str(&parts.join(", "))
    }
}

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// RFC 1123, RFC 850 and asctime dates, as epoch milliseconds.
pub(crate) fn parse_http_date(value: &str) -> Option<i64> {
    let (mut day, mut month, mut year, mut time) = (None, None, None, None);
    for token in value.split([' ', ',', '-', '\t']).filter(|t| !t.is_empty()) {
        if token.contains(':') {
            let parts: Vec<i32> = token.split(':').map_while(|p| p.parse().ok()).collect();
            if let [h, m, s] = parts[..] {
                time = Some((h, m, s));
            }
        } else if let Ok(number) = token.parse::<i32>() {
            if day.is_none() && token.len() <= 2 {
                day = Some(number);
            } else if year.is_none() {
                year = Some(match token.len() {
                    2 if number < 70 => number + 2000,
                    2 => number + 1900,
                    _ => number,
                });
            }
        } else if month.is_none() {
            month = MONTHS
                .iter()
                .position(|m| token.get(..3).is_some_and(|t| t.eq_ignore_ascii_case(m)));
        }
    }
    let (h, m, s) = time?;
    Some(civil::compose(year?, month? as i32, day?, h, m, s, 0))
}

pub(crate) fn format_http_date(millis: i64) -> String {
    let (year, month, day, h, m, s, _) = civil::components(millis);
    let weekday = (millis.div_euclid(civil::DAY_MS) + 4).rem_euclid(7) as usize;
    format!(
        "{}, {day:02} {} {year} {h:02}:{m:02}:{s:02} GMT",
        DAYS[weekday],
        MONTHS[(month - 1) as usize]
    )
}

#[derive(Debug, Clone)]
pub(crate) struct CachedResponse {
    pub code: i32,
    pub message: String,
    pub headers: HeaderList,
    pub body: Vec<u8>,
    /// The request headers named by `Vary`, as sent.
    vary: Vec<(String, Vec<String>)>,
    pub sent_at: i64,
    pub received_at: i64,
}

/// What `CacheInterceptor` does with a request.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Strategy {
    /// Answer from the cache. `stale` adds the `Warning` header.
    Cached { stale: bool },
    /// Ask the server whether the stored response is still good.
    Validate { header: &'static str, value: String },
    Network,
    /// `only-if-cached` without a usable response: a 504 without networking.
    Unsatisfiable,
}

impl CachedResponse {
    fn age_ms(&self, now: i64) -> i64 {
        let served = header(&self.headers, "Date").and_then(parse_http_date);
        let apparent = served.map_or(0, |served| (self.received_at - served).max(0));
        let age_header = i64::from(non_negative_int(header(&self.headers, "Age"), -1));
        let received = apparent.max(age_header * 1000);
        received + (self.received_at - self.sent_at) + (now - self.received_at)
    }

    fn lifetime_ms(&self, control: &CacheControl) -> i64 {
        if control.max_age != -1 {
            return i64::from(control.max_age) * 1000;
        }
        let Some(expires) = header(&self.headers, "Expires") else {
            return 0;
        };
        // An unparsable date ("0", "-1") means already expired.
        let Some(expires) = parse_http_date(expires) else {
            return 0;
        };
        let served = header(&self.headers, "Date").and_then(parse_http_date);
        (expires - served.unwrap_or(self.received_at)).max(0)
    }
}

pub(crate) fn strategy(
    cached: Option<&CachedResponse>,
    request_headers: &[(String, String)],
    now: i64,
) -> Strategy {
    let request = CacheControl::parse(request_headers);
    let candidate = candidate(cached, &request, request_headers, now);
    match candidate {
        Strategy::Cached { .. } => candidate,
        _ if request.only_if_cached => Strategy::Unsatisfiable,
        _ => candidate,
    }
}

fn candidate(
    cached: Option<&CachedResponse>,
    request: &CacheControl,
    request_headers: &[(String, String)],
    now: i64,
) -> Strategy {
    let Some(cached) = cached else {
        return Strategy::Network;
    };
    if request.no_store
        || request.no_cache
        || header(request_headers, "If-Modified-Since").is_some()
        || header(request_headers, "If-None-Match").is_some()
    {
        return Strategy::Network;
    }
    let response = CacheControl::parse(&cached.headers);
    let age = cached.age_ms(now);
    let mut fresh = cached.lifetime_ms(&response);
    if request.max_age != -1 {
        fresh = fresh.min(i64::from(request.max_age) * 1000);
    }
    let min_fresh = i64::from(request.min_fresh.max(0)) * 1000;
    let max_stale = if !response.must_revalidate && request.max_stale != -1 {
        i64::from(request.max_stale) * 1000
    } else {
        0
    };
    if !response.no_cache && age + min_fresh < fresh + max_stale {
        return Strategy::Cached {
            stale: age + min_fresh >= fresh,
        };
    }
    for (stored, name) in [
        ("ETag", "If-None-Match"),
        ("Last-Modified", "If-Modified-Since"),
        ("Date", "If-Modified-Since"),
    ] {
        if let Some(value) = header(&cached.headers, stored) {
            return Strategy::Validate {
                header: name,
                value: value.to_string(),
            };
        }
    }
    Strategy::Network
}

/// The stored headers updated with those of a `304`.
pub(crate) fn combine_headers(cached: &[(String, String)], network: &[(String, String)]) -> HeaderList {
    let is = |name: &str, list: &[&str]| list.iter().any(|h| h.eq_ignore_ascii_case(name));
    let content = |name: &str| is(name, &["Content-Length", "Content-Encoding", "Content-Type"]);
    let hop_by_hop = |name: &str| {
        is(
            name,
            &[
                "Connection",
                "Keep-Alive",
                "Proxy-Authenticate",
                "Proxy-Authorization",
                "TE",
                "Trailers",
                "Transfer-Encoding",
                "Upgrade",
            ],
        )
    };
    let mut out: HeaderList = cached
        .iter()
        .filter(|(k, v)| {
            !(k.eq_ignore_ascii_case("Warning") && v.starts_with('1'))
                && (content(k) || hop_by_hop(k) || header(network, k).is_none())
        })
        .cloned()
        .collect();
    out.extend(
        network
            .iter()
            .filter(|(k, _)| !content(k) && !hop_by_hop(k))
            .cloned(),
    );
    out
}

struct Entry {
    response: CachedResponse,
    size: usize,
    used: u64,
}

/// Every `okhttp3.Cache` of a VM, keyed by directory and URL.
#[derive(Default)]
pub struct HttpCache {
    entries: HashMap<(String, String), Entry>,
    clock: u64,
    /// Set while the host only wants to see a request: the made-up answers
    /// must not be stored.
    pub read_only: bool,
}

impl HttpCache {
    /// `vary` returns the values the request sends for a header.
    pub(crate) fn get(
        &mut self,
        dir: &str,
        url: &str,
        mut vary: impl FnMut(&str) -> Vec<String>,
    ) -> Option<CachedResponse> {
        self.clock += 1;
        let entry = self.entries.get_mut(&(dir.to_string(), url.to_string()))?;
        if entry.response.vary.iter().any(|(name, sent)| vary(name) != *sent) {
            return None;
        }
        entry.used = self.clock;
        Some(entry.response.clone())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn put(
        &mut self,
        dir: &str,
        url: &str,
        max_size: usize,
        code: i32,
        message: &str,
        headers: &[(String, String)],
        body: &[u8],
        times: (i64, i64),
        mut vary: impl FnMut(&str) -> Vec<String>,
    ) {
        if self.read_only {
            return;
        }
        let fields: Vec<String> = header_values(headers, "Vary")
            .iter()
            .flat_map(|v| v.split(','))
            .map(|v| v.trim().to_ascii_lowercase())
            .filter(|v| !v.is_empty())
            .collect();
        let max_size = max_size.min(MAX_BYTES);
        let size = url.len()
            + body.len()
            + headers.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>();
        if fields.iter().any(|f| f == "*") || size > max_size {
            self.remove(dir, url);
            return;
        }
        self.clock += 1;
        let response = CachedResponse {
            code,
            message: message.to_string(),
            headers: headers.to_vec(),
            body: body.to_vec(),
            vary: fields.into_iter().map(|f| (f.clone(), vary(&f))).collect(),
            sent_at: times.0,
            received_at: times.1,
        };
        self.entries.insert(
            (dir.to_string(), url.to_string()),
            Entry {
                response,
                size,
                used: self.clock,
            },
        );
        self.trim(Some(dir), max_size);
        self.trim(None, MAX_BYTES);
    }

    /// Drops the least recently used entries (of `dir`, or of all) above `limit`.
    fn trim(&mut self, dir: Option<&str>, limit: usize) {
        loop {
            let scope = self
                .entries
                .iter()
                .filter(|((d, _), _)| dir.map_or(true, |dir| dir == d));
            let mut total = 0;
            let mut oldest: Option<(&(String, String), u64)> = None;
            for (key, entry) in scope {
                total += entry.size;
                if oldest.map_or(true, |(_, used)| entry.used < used) {
                    oldest = Some((key, entry.used));
                }
            }
            if total <= limit {
                return;
            }
            let Some(key) = oldest.map(|(key, _)| key.clone()) else {
                return;
            };
            self.entries.remove(&key);
        }
    }

    pub(crate) fn remove(&mut self, dir: &str, url: &str) {
        if !self.read_only {
            self.entries.remove(&(dir.to_string(), url.to_string()));
        }
    }

    pub(crate) fn evict_all(&mut self, dir: &str) {
        self.entries.retain(|(d, _), _| d != dir);
    }

    pub(crate) fn size(&self, dir: &str) -> usize {
        self.entries
            .iter()
            .filter(|((d, _), _)| d == dir)
            .map(|(_, e)| e.size)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(list: &[(&str, &str)]) -> HeaderList {
        list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn cached(list: &[(&str, &str)]) -> CachedResponse {
        CachedResponse {
            code: 200,
            message: "OK".into(),
            headers: headers(list),
            body: Vec::new(),
            vary: Vec::new(),
            sent_at: 1_000_000,
            received_at: 1_000_000,
        }
    }

    #[test]
    fn dates_round_trip() {
        let millis = 784_111_777_000;
        assert_eq!(format_http_date(millis), "Sun, 06 Nov 1994 08:49:37 GMT");
        for text in [
            "Sun, 06 Nov 1994 08:49:37 GMT",
            "Sunday, 06-Nov-94 08:49:37 GMT",
            "Sun Nov  6 08:49:37 1994",
        ] {
            assert_eq!(parse_http_date(text), Some(millis), "{text}");
        }
        assert_eq!(parse_http_date("0"), None);
        assert_eq!(parse_http_date("-1"), None);
    }

    #[test]
    fn cache_control_text() {
        let control = CacheControl {
            no_cache: true,
            max_age: 600,
            max_stale: i32::MAX,
            only_if_cached: true,
            ..CacheControl::default()
        };
        assert_eq!(
            control.to_string(),
            "no-cache, max-age=600, max-stale=2147483647, only-if-cached"
        );
        let parsed = CacheControl::parse(&headers(&[(
            "cache-control",
            "Private=\"a, no-store\", MAX-AGE=5, max-stale",
        )]));
        assert!(parsed.is_private && !parsed.no_store);
        assert_eq!((parsed.max_age, parsed.max_stale), (5, i32::MAX));
        assert_eq!(parsed.to_string(), "Private=\"a, no-store\", MAX-AGE=5, max-stale");
    }

    #[test]
    fn freshness() {
        let hour = cached(&[("Cache-Control", "max-age=3600")]);
        let at = |c: &CachedResponse, request: &[(&str, &str)], seconds: i64| {
            strategy(Some(c), &headers(request), 1_000_000 + seconds * 1000)
        };
        assert_eq!(at(&hour, &[], 3599), Strategy::Cached { stale: false });
        assert_eq!(at(&hour, &[], 3600), Strategy::Network);
        let short = [("Cache-Control", "max-age=600")];
        assert_eq!(at(&hour, &short, 599), Strategy::Cached { stale: false });
        assert_eq!(at(&hour, &short, 600), Strategy::Network);
        let force = [("Cache-Control", "max-stale=2147483647, only-if-cached")];
        assert_eq!(at(&hour, &force, 9999), Strategy::Cached { stale: true });
        assert_eq!(strategy(None, &headers(&force), 0), Strategy::Unsatisfiable);
        assert_eq!(at(&hour, &[("Cache-Control", "no-cache")], 1), Strategy::Network);

        let tagged = cached(&[("Cache-Control", "no-cache"), ("ETag", "\"a\"")]);
        let validate = Strategy::Validate {
            header: "If-None-Match",
            value: "\"a\"".into(),
        };
        assert_eq!(at(&tagged, &[], 0), validate);

        let expires = cached(&[
            ("Date", "Sun, 06 Nov 1994 08:00:00 GMT"),
            ("Expires", "Sun, 06 Nov 1994 09:00:00 GMT"),
        ]);
        assert_eq!(expires.lifetime_ms(&CacheControl::default()), 3_600_000);
    }

    #[test]
    fn store_respects_vary_and_size() {
        let mut cache = HttpCache::default();
        let body = vec![0u8; 3 * 1024 * 1024];
        let vary = headers(&[("Vary", "Accept, User-Agent")]);
        cache.put("d", "a", MAX_BYTES, 200, "OK", &vary, &body, (0, 0), |n| vec![n.to_string()]);
        assert!(cache.get("d", "a", |n| vec![n.to_string()]).is_some());
        assert!(cache.get("d", "a", |_| Vec::new()).is_none());
        cache.put("d", "b", MAX_BYTES, 200, "OK", &[], &body, (0, 0), |_| Vec::new());
        assert!(cache.get("d", "a", |n| vec![n.to_string()]).is_some());
        cache.put("e", "c", MAX_BYTES, 200, "OK", &[], &body, (0, 0), |_| Vec::new());
        assert!(cache.get("d", "b", |_| Vec::new()).is_none(), "least recently used goes first");
        assert!(cache.get("e", "c", |_| Vec::new()).is_some());
        let star = headers(&[("Vary", "*")]);
        cache.put("d", "a", MAX_BYTES, 200, "OK", &star, &[], (0, 0), |_| Vec::new());
        assert!(cache.get("d", "a", |_| Vec::new()).is_none());
    }
}
