//! wasm: running a `Call`, layered like OkHttp's `RealCall`:
//!
//! application interceptors → follow-ups (redirects, 401) → cookies → cache →
//! network interceptors → host.
//!
//! The host follows redirects itself and only reports where it ended up. That
//! is replayed as a hop: the first request gets a `302` to the final URL, and
//! the request that follows is answered with what the host already fetched.
//! Everything that watches single hops (network interceptors,
//! `followRedirects(false)`, `priorResponse`, the cache) then works as usual.

use super::*;
use crate::vm::native::http_cache::{
    self, combine_headers, header, CacheControl, CachedResponse, HeaderList, Strategy,
};
use crate::vm::object::{HttpClientConfig, ResponseLinks};

const CALL: &str = "Lokhttp3/Call;";
const CACHE: &str = "Lokhttp3/Cache;";
const INTERCEPT_SIG: &str = "(Lokhttp3/Interceptor$Chain;)Lokhttp3/Response;";
const MAX_FOLLOW_UPS: usize = 20;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

// ---------------------------------------------------------------------------
// OkHttpClient settings
// ---------------------------------------------------------------------------

pub(crate) fn client_config(vm: &mut Vm, client: JValue) -> Result<HttpClientConfig, NatErr> {
    if let Some(Native::OkHttpClient { config, .. }) = payload(vm, client) {
        return Ok(config.clone());
    }
    // The app's own client, which has a cache (Mihon's NetworkHelper).
    let cache = alloc(
        vm,
        CACHE,
        Native::Cache {
            dir: http_cache::APP_CACHE_DIR.into(),
            max_size: http_cache::MAX_BYTES,
            closed: false,
        },
    )?;
    Ok(HttpClientConfig::new(cache))
}

fn builder_config(vm: &mut Vm, builder: JValue) -> Result<&mut HttpClientConfig, NatErr> {
    let error = npe(vm);
    match payload_mut(vm, builder) {
        Some(Native::OkHttpBuilder { config, .. }) => Ok(config),
        _ => Err(error),
    }
}

fn reference(v: JValue) -> JValue {
    if v.is_null_ref() {
        JValue::Null
    } else {
        v
    }
}

fn builder_cache(vm: &mut Vm, args: &[JValue]) -> R {
    builder_config(vm, args[0])?.cache = reference(args[1]);
    Ok(args[0])
}

fn builder_cookie_jar(vm: &mut Vm, args: &[JValue]) -> R {
    // The app's jar is the same as not setting one: the host owns it.
    let app_jar = matches!(payload(vm, args[1]), Some(Native::Opaque));
    builder_config(vm, args[0])?.cookie_jar = if app_jar { JValue::Null } else { args[1] };
    Ok(args[0])
}

fn builder_authenticator(vm: &mut Vm, args: &[JValue]) -> R {
    builder_config(vm, args[0])?.authenticator = reference(args[1]);
    Ok(args[0])
}

fn builder_follow_redirects(vm: &mut Vm, args: &[JValue]) -> R {
    let on = bool_of(vm, args[1]);
    builder_config(vm, args[0])?.follow_redirects = on;
    Ok(args[0])
}

fn builder_follow_ssl_redirects(vm: &mut Vm, args: &[JValue]) -> R {
    let on = bool_of(vm, args[1]);
    builder_config(vm, args[0])?.follow_ssl_redirects = on;
    Ok(args[0])
}

fn client_cache(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(client_config(vm, args[0])?.cache)
}

fn client_cookie_jar(vm: &mut Vm, args: &[JValue]) -> R {
    let jar = client_config(vm, args[0])?.cookie_jar;
    if jar.is_null_ref() {
        alloc(vm, "Lokhttp3/CookieJar;", Native::Opaque)
    } else {
        Ok(jar)
    }
}

fn client_follow_redirects(vm: &mut Vm, args: &[JValue]) -> R {
    let on = client_config(vm, args[0])?.follow_redirects;
    Ok(JValue::Int(i32::from(on)))
}

fn client_network_interceptors(vm: &mut Vm, args: &[JValue]) -> R {
    let items = match payload(vm, args[0]) {
        Some(Native::OkHttpClient {
            network_interceptors,
            ..
        }) => network_interceptors.clone(),
        _ => Vec::new(),
    };
    list_alloc(vm, items)
}

// ---------------------------------------------------------------------------
// Cache
// ---------------------------------------------------------------------------

fn cache_init(vm: &mut Vm, args: &[JValue]) -> R {
    let dir = to_string_of(vm, args[1])?;
    let max_size = usize::try_from(long_of(vm, args[2])).unwrap_or(0);
    let JValue::Obj(this) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::Cache {
        dir,
        max_size,
        closed: false,
    });
    Ok(JValue::Null)
}

fn cache_dir(vm: &mut Vm, cache: JValue) -> Result<String, NatErr> {
    match payload(vm, cache) {
        Some(Native::Cache { dir, .. }) => Ok(dir.clone()),
        _ => Err(npe(vm)),
    }
}

fn cache_close(vm: &mut Vm, args: &[JValue]) -> R {
    match payload_mut(vm, args[0]) {
        Some(Native::Cache { closed, .. }) => *closed = true,
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

fn cache_evict_all(vm: &mut Vm, args: &[JValue]) -> R {
    let dir = cache_dir(vm, args[0])?;
    vm.http_cache.evict_all(&dir);
    Ok(JValue::Null)
}

fn cache_delete(vm: &mut Vm, args: &[JValue]) -> R {
    cache_evict_all(vm, args)?;
    cache_close(vm, args)
}

fn cache_flush(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

fn cache_size(vm: &mut Vm, args: &[JValue]) -> R {
    let dir = cache_dir(vm, args[0])?;
    Ok(JValue::Long(vm.http_cache.size(&dir) as i64))
}

fn cache_max_size(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Cache { max_size, .. }) => Ok(JValue::Long(*max_size as i64)),
        _ => Err(npe(vm)),
    }
}

// ---------------------------------------------------------------------------
// Call and Interceptor.Chain
// ---------------------------------------------------------------------------

pub(crate) fn okhttp_client_new_call(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::OkHttpClient { .. }) | Some(Native::Opaque) => {}
        _ => return Err(npe(vm)),
    };
    alloc(
        vm,
        CALL,
        Native::Call {
            request: args[1],
            client: args[0],
            canceled: false,
            cacheless: false,
        },
    )
}

pub(crate) fn okhttp_call_execute(vm: &mut Vm, args: &[JValue]) -> R {
    let call = args[0];
    let (request, client) = match payload(vm, call) {
        Some(Native::Call {
            request, client, ..
        }) => (*request, *client),
        // legacy: Call payload was a bare Request
        Some(Native::Request { .. }) => (call, JValue::Null),
        _ => return Err(npe(vm)),
    };
    check_canceled(vm, call)?;
    let interceptors = match payload(vm, client) {
        Some(Native::OkHttpClient { interceptors, .. }) => interceptors.clone(),
        _ => Vec::new(),
    };
    proceed(vm, interceptors, 0, request, call, false)
}

fn okhttp_call_enqueue(vm: &mut Vm, args: &[JValue]) -> R {
    let call = args[0];
    let callback = args[1];
    match okhttp_call_execute(vm, &[call]) {
        Ok(response) => {
            inv_virt(
                vm,
                callback,
                "onResponse",
                "(Lokhttp3/Call;Lokhttp3/Response;)V",
                &[call, response],
            )?;
        }
        Err(NatErr::Throw(error)) => {
            inv_virt(
                vm,
                callback,
                "onFailure",
                "(Lokhttp3/Call;Ljava/io/IOException;)V",
                &[call, JValue::Obj(error)],
            )?;
        }
        Err(error) => return Err(error),
    }
    Ok(JValue::Null)
}

fn call_request(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Call { request, .. }) => Ok(*request),
        _ => Err(npe(vm)),
    }
}

fn check_canceled(vm: &mut Vm, call: JValue) -> Result<(), NatErr> {
    match payload(vm, call) {
        Some(Native::Call { canceled: true, .. }) => Err(ioe(vm, "Canceled")),
        _ => Ok(()),
    }
}

/// Hands the request to `interceptors[pos]`, or to the next layer after the
/// last one.
fn proceed(
    vm: &mut Vm,
    interceptors: Vec<JValue>,
    pos: usize,
    request: JValue,
    call: JValue,
    network: bool,
) -> R {
    let Some(&interceptor) = interceptors.get(pos) else {
        return if network {
            host_execute(vm, request, call)
        } else {
            follow_ups(vm, request, call)
        };
    };
    let chain = alloc(
        vm,
        "Lokhttp3/Interceptor$Chain;",
        Native::Chain {
            interceptors,
            pos: pos + 1,
            request,
            call,
            network,
        },
    )?;
    vm.invoke_virtual_args(interceptor, "intercept", INTERCEPT_SIG, vec![chain])
        .map_err(nat_fatal)
}

/// `Chain.proceed(request)`. Each step gets a chain of its own, so an
/// interceptor can proceed again (a retry) and still go through everything
/// behind it.
pub(crate) fn chain_proceed(vm: &mut Vm, args: &[JValue]) -> R {
    let (interceptors, pos, call, network) = match payload(vm, args[0]) {
        Some(Native::Chain {
            interceptors,
            pos,
            call,
            network,
            ..
        }) => (interceptors.clone(), *pos, *call, *network),
        _ => return Err(npe(vm)),
    };
    proceed(vm, interceptors, pos, args[1], call, network)
}

pub(crate) fn chain_request(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Chain { request, .. }) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(*request)
}

fn chain_call(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Chain { call, .. }) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(*call)
}

/// Null for application interceptors, as in OkHttp.
fn chain_connection(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Chain { network: true, .. }) => {
            alloc(vm, "Lokhttp3/Connection;", Native::Opaque)
        }
        _ => Ok(JValue::Null),
    }
}

// ---------------------------------------------------------------------------
// follow-ups
// ---------------------------------------------------------------------------

struct RequestData {
    url: String,
    method: String,
    headers: HeaderList,
    body: Option<JValue>,
    tags: Vec<(String, JValue)>,
}

fn request_data(vm: &mut Vm, request: JValue) -> Result<RequestData, NatErr> {
    match payload(vm, request) {
        Some(Native::Request {
            url,
            method,
            headers,
            body,
            tags,
        }) => Ok(RequestData {
            url: url.clone(),
            method: method.clone(),
            headers: headers.clone(),
            body: *body,
            tags: tags.clone(),
        }),
        _ => Err(npe(vm)),
    }
}

fn request_alloc(vm: &mut Vm, data: RequestData) -> R {
    alloc(
        vm,
        REQUEST,
        Native::Request {
            url: data.url,
            method: data.method,
            headers: data.headers,
            body: data.body,
            tags: data.tags,
        },
    )
}

fn set_header(headers: &mut HeaderList, name: &str, value: String) {
    remove_header(headers, name);
    headers.push((name.to_string(), value));
}

fn remove_header(headers: &mut HeaderList, name: &str) {
    headers.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
}

fn follow_ups(vm: &mut Vm, request: JValue, call: JValue) -> R {
    let client = match payload(vm, call) {
        Some(Native::Call { client, .. }) => *client,
        _ => JValue::Null,
    };
    let config = client_config(vm, client)?;
    let mut request = request;
    let mut prior = JValue::Null;
    let mut prior_code = 0;
    vm.followed = None;
    for _ in 0..=MAX_FOLLOW_UPS {
        let response = with_cookies(vm, &config, client, request, call)?;
        let stripped = if prior.is_null_ref() {
            JValue::Null
        } else {
            without_body(vm, prior)?
        };
        let code = match payload_mut(vm, response) {
            Some(Native::Response { prior, code, .. }) => {
                if !stripped.is_null_ref() {
                    *prior = stripped;
                }
                *code
            }
            _ => return Err(npe(vm)),
        };
        let Some(next) = follow_up(vm, &config, request, response, prior_code)? else {
            vm.followed = None;
            return Ok(response);
        };
        check_canceled(vm, call)?;
        request = next;
        prior = response;
        prior_code = code;
    }
    Err(ioe(
        vm,
        format!("Too many follow-up requests: {}", MAX_FOLLOW_UPS + 1),
    ))
}

/// The request to send after `response`, if any.
fn follow_up(
    vm: &mut Vm,
    config: &HttpClientConfig,
    request: JValue,
    response: JValue,
    prior_code: i32,
) -> Result<Option<JValue>, NatErr> {
    let (code, headers) = match payload(vm, response) {
        Some(Native::Response { code, headers, .. }) => (*code, headers.clone()),
        _ => return Err(npe(vm)),
    };
    match code {
        401 if !config.authenticator.is_null_ref() => {
            let next = inv_virt(
                vm,
                config.authenticator,
                "authenticate",
                "(Lokhttp3/Route;Lokhttp3/Response;)Lokhttp3/Request;",
                &[JValue::Null, response],
            )?;
            Ok(Some(next).filter(|next| !next.is_null_ref()))
        }
        300 | 301 | 302 | 303 | 307 | 308 if config.follow_redirects => {
            let mut data = request_data(vm, request)?;
            let target = header(&headers, "Location")
                .and_then(|link| http_resolve(&data.url, link));
            let Some(target) = target else {
                return Ok(None);
            };
            let origin = |url: &str| http_url_parts(url).map(|(scheme, host, ..)| (scheme, host));
            let (from, to) = (origin(&data.url), origin(&target));
            if !config.follow_ssl_redirects && from.as_ref().map(|o| &o.0) != to.as_ref().map(|o| &o.0) {
                return Ok(None);
            }
            if !matches!(data.method.as_str(), "GET" | "HEAD") && !matches!(code, 307 | 308) {
                data.method = "GET".into();
                data.body = None;
                for name in ["Transfer-Encoding", "Content-Length", "Content-Type"] {
                    remove_header(&mut data.headers, name);
                }
            }
            if from != to {
                remove_header(&mut data.headers, "Authorization");
            }
            data.url = target;
            request_alloc(vm, data).map(Some)
        }
        408 if prior_code != 408 && header(&headers, "Retry-After").map_or(true, |v| v == "0") => {
            Ok(Some(request))
        }
        503 if prior_code != 503 && header(&headers, "Retry-After") == Some("0") => {
            Ok(Some(request))
        }
        _ => Ok(None),
    }
}

// ---------------------------------------------------------------------------
// cookies
// ---------------------------------------------------------------------------

/// Runs one hop. Cookies of the app's jar are handled by the host; a client
/// with a `CookieJar` of its own is asked here.
fn with_cookies(
    vm: &mut Vm,
    config: &HttpClientConfig,
    client: JValue,
    request: JValue,
    call: JValue,
) -> R {
    let mut sent = request;
    let mut url = JValue::Null;
    if !config.cookie_jar.is_null_ref() {
        url = request_url(vm, &[request])?;
        let list = inv_virt(
            vm,
            config.cookie_jar,
            "loadForRequest",
            "(Lokhttp3/HttpUrl;)Ljava/util/List;",
            &[url],
        )?;
        let mut pairs = Vec::new();
        for cookie in coll_elems(vm, list)? {
            if let Some(Native::Cookie(cookie)) = payload(vm, cookie) {
                pairs.push(format!("{}={}", cookie.name, cookie.value));
            }
        }
        if !pairs.is_empty() {
            let mut data = request_data(vm, request)?;
            set_header(&mut data.headers, "Cookie", pairs.join("; "));
            sent = request_alloc(vm, data)?;
        }
    }
    let response = with_cache(vm, config, client, sent, call)?;
    let headers = match payload_mut(vm, response) {
        Some(Native::Response {
            request: of, headers, ..
        }) => {
            *of = request;
            if url.is_null_ref() {
                return Ok(response);
            }
            headers.clone()
        }
        _ => return Err(npe(vm)),
    };
    let mut cookies = Vec::new();
    for (_, value) in headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("Set-Cookie")) {
        let value = vm.alloc_string(value);
        let cookie = cookie_companion_parse(vm, &[JValue::Null, url, value])?;
        if !cookie.is_null_ref() {
            cookies.push(cookie);
        }
    }
    if !cookies.is_empty() {
        let cookies = list_alloc(vm, cookies)?;
        inv_virt(
            vm,
            config.cookie_jar,
            "saveFromResponse",
            "(Lokhttp3/HttpUrl;Ljava/util/List;)V",
            &[url, cookies],
        )?;
    }
    Ok(response)
}

// ---------------------------------------------------------------------------
// cache
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct ResponseData {
    code: i32,
    message: String,
    headers: HeaderList,
    body: Option<Vec<u8>>,
    links: ResponseLinks,
}

fn response_alloc(vm: &mut Vm, data: ResponseData, request: JValue) -> R {
    alloc(
        vm,
        RESPONSE,
        Native::Response {
            code: data.code,
            message: data.message,
            headers: data.headers,
            body: data.body,
            request,
            prior: JValue::Null,
            links: data.links,
        },
    )
}

/// The copy OkHttp links as `priorResponse`, `cacheResponse`, `networkResponse`.
fn without_body(vm: &mut Vm, response: JValue) -> R {
    let (data, request) = match payload(vm, response) {
        Some(Native::Response {
            code,
            message,
            headers,
            request,
            ..
        }) => (
            ResponseData {
                code: *code,
                message: message.clone(),
                headers: headers.clone(),
                body: None,
                links: ResponseLinks::default(),
            },
            *request,
        ),
        _ => return Err(npe(vm)),
    };
    response_alloc(vm, data, request)
}

/// The response for a cache hit, linked to the stored one.
fn from_cache(vm: &mut Vm, entry: CachedResponse, request: JValue) -> Result<ResponseData, NatErr> {
    let mut data = ResponseData {
        code: entry.code,
        message: entry.message,
        headers: entry.headers,
        body: None,
        links: ResponseLinks::default(),
    };
    data.links.cache = response_alloc(vm, data.clone(), request)?;
    data.body = Some(entry.body);
    Ok(data)
}

/// The cache a call reads and writes: its directory and size limit.
fn call_cache(vm: &Vm, config: &HttpClientConfig, call: JValue) -> Option<(String, usize)> {
    if matches!(payload(vm, call), Some(Native::Call { cacheless: true, .. })) {
        return None;
    }
    match payload(vm, config.cache) {
        Some(Native::Cache {
            dir,
            max_size,
            closed: false,
        }) => Some((dir.clone(), *max_size)),
        _ => None,
    }
}

fn values(headers: &[(String, String)], name: &str) -> Vec<String> {
    headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
        .collect()
}

fn with_cache(
    vm: &mut Vm,
    config: &HttpClientConfig,
    client: JValue,
    request: JValue,
    call: JValue,
) -> R {
    let cache = call_cache(vm, config, call);
    let data = request_data(vm, request)?;
    let sent = sent_headers(vm, config, &data.url, &data.headers);
    let now = now_ms();
    let mut stored = match &cache {
        Some((dir, _)) if data.method == "GET" => {
            vm.http_cache.get(dir, &data.url, |name| values(&sent, name))
        }
        _ => None,
    };
    let mut network_request = request;
    match http_cache::strategy(stored.as_ref(), &data.headers, now) {
        Strategy::Unsatisfiable => {
            let gone = ResponseData {
                code: 504,
                message: "Unsatisfiable Request (only-if-cached)".into(),
                headers: Vec::new(),
                body: Some(Vec::new()),
                links: ResponseLinks::default(),
            };
            return response_alloc(vm, gone, request);
        }
        Strategy::Cached { stale } => {
            let entry = stored.expect("cached response");
            let mut hit = from_cache(vm, entry, request)?;
            if stale {
                let warning = "110 HttpURLConnection \"Response is stale\"";
                hit.headers.push(("Warning".into(), warning.into()));
            }
            return response_alloc(vm, hit, request);
        }
        Strategy::Validate { header, value } => {
            let mut conditional = request_data(vm, request)?;
            set_header(&mut conditional.headers, header, value);
            network_request = request_alloc(vm, conditional)?;
        }
        Strategy::Network => stored = None,
    }

    let interceptors = match payload(vm, client) {
        Some(Native::OkHttpClient {
            network_interceptors,
            ..
        }) => network_interceptors.clone(),
        _ => Vec::new(),
    };
    let response = proceed(vm, interceptors, 0, network_request, call, true)?;
    let received = now_ms();
    let network = without_body(vm, response)?;
    let (code, headers) = match payload(vm, response) {
        Some(Native::Response { code, headers, .. }) => (*code, headers.clone()),
        _ => return Err(npe(vm)),
    };

    if let Some(entry) = stored {
        if code == 304 {
            let mut hit = from_cache(vm, entry, request)?;
            hit.headers = combine_headers(&hit.headers, &headers);
            hit.links.network = network;
            store(vm, &cache, &data.url, &hit, (now, received), &sent);
            return response_alloc(vm, hit, request);
        }
        let old = from_cache(vm, entry, request)?.links.cache;
        if let Some(Native::Response { links, .. }) = payload_mut(vm, response) {
            links.cache = old;
        }
    }
    let of = match payload_mut(vm, response) {
        Some(Native::Response { links, request, .. }) => {
            links.network = network;
            *request
        }
        _ => return Err(npe(vm)),
    };
    let Some((dir, _)) = &cache else {
        return Ok(response);
    };
    if matches!(data.method.as_str(), "POST" | "PATCH" | "PUT" | "DELETE" | "MOVE") {
        vm.http_cache.remove(dir, &data.url);
    } else if data.method == "GET" && code == 200 {
        let fresh = match payload(vm, response) {
            Some(Native::Response {
                message,
                body,
                links,
                ..
            }) => ResponseData {
                code,
                message: message.clone(),
                headers,
                body: body.clone(),
                links: *links,
            },
            _ => return Err(npe(vm)),
        };
        let private = CacheControl::parse(&data.headers).no_store
            || CacheControl::parse(&fresh.headers).no_store;
        if !private {
            // `Vary` is about the request that went out, which a network
            // interceptor may have changed.
            let sent = match request_data(vm, of) {
                Ok(of) => sent_headers(vm, config, &of.url, &of.headers),
                Err(_) => sent,
            };
            store(vm, &cache, &data.url, &fresh, (now, received), &sent);
        }
    }
    Ok(response)
}

fn store(
    vm: &mut Vm,
    cache: &Option<(String, usize)>,
    url: &str,
    data: &ResponseData,
    times: (i64, i64),
    sent: &[(String, String)],
) {
    if let Some((dir, max_size)) = cache {
        vm.http_cache.put(
            dir,
            url,
            *max_size,
            data.code,
            &data.message,
            &data.headers,
            data.body.as_deref().unwrap_or_default(),
            times,
            |name| values(sent, name),
        );
    }
}

// ---------------------------------------------------------------------------
// host
// ---------------------------------------------------------------------------

/// Adds the headers the host layer fills in when a request lacks them.
fn add_host_headers(vm: &Vm, url: &str, headers: &mut HeaderList) {
    if let Some(resolve) = &vm.host_headers {
        let (ua, cookie) = resolve(&url_host_and_path(url).0);
        for (name, value) in [("User-Agent", ua), ("Cookie", cookie)] {
            if let Some(value) = value {
                if header(headers, name).is_none() {
                    headers.push((name.to_string(), value));
                }
            }
        }
    }
    // Mirrors UserAgentInterceptor for clients that do not run it.
    if let Some(ua) = vm.default_user_agent.as_ref().filter(|s| !s.is_empty()) {
        if !headers
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("User-Agent") && !v.is_empty())
        {
            set_header(headers, "User-Agent", ua.clone());
        }
    }
}

/// The headers as they leave the app, for `Vary`.
fn sent_headers(
    vm: &Vm,
    config: &HttpClientConfig,
    url: &str,
    headers: &[(String, String)],
) -> HeaderList {
    let mut out = headers.to_vec();
    add_host_headers(vm, url, &mut out);
    if let Some(jar) = vm.cookie_store.as_ref().filter(|_| config.cookie_jar.is_null_ref()) {
        for (name, value) in (jar.load)(url) {
            out.push(("Cookie".into(), format!("{name}={value}")));
        }
    }
    out
}

/// Whether two URLs name the same resource, however they are escaped. Hosts
/// drop or keep the fragment as they like, so it does not count.
fn same_url(a: &str, b: &str) -> bool {
    let plain = |url: &str| {
        let url = canonical_http_url(url, true).unwrap_or_else(|| url.to_string());
        percent_decode(url.split('#').next().unwrap_or_default(), false)
    };
    plain(a) == plain(b)
}

/// The body to send and its media type; runs `writeTo` of guest classes.
pub(crate) fn body_parts(
    vm: &mut Vm,
    body: Option<JValue>,
) -> Result<(Option<Vec<u8>>, Option<String>), NatErr> {
    let Some(body) = body.filter(|b| !b.is_null_ref()) else {
        return Ok((None, None));
    };
    if let Some(bytes) = request_body_bytes(vm, &Some(body)) {
        let media_type = match payload(vm, body) {
            Some(Native::FormBody(_)) => Some("application/x-www-form-urlencoded".to_string()),
            Some(Native::RequestBody { content_type, .. }) => content_type.clone(),
            _ => None,
        };
        return Ok((Some(bytes), media_type));
    }
    let media_type = inv_virt(vm, body, "contentType", "()Lokhttp3/MediaType;", &[])?;
    let media_type = media_type_of(vm, media_type);
    let sink = alloc(vm, "Lokio/Buffer;", Native::OkioBuf { bytes: Vec::new(), pos: 0 })?;
    inv_virt(vm, body, "writeTo", "(Lokio/BufferedSink;)V", &[sink])?;
    let bytes = match payload(vm, sink) {
        Some(Native::OkioBuf { bytes, .. }) => bytes.clone(),
        _ => Vec::new(),
    };
    Ok((Some(bytes), media_type))
}

/// Runs the real host HTTP request for `request` and wraps it as a Response.
/// The registered host header resolver (see
/// [`Context::set_host_headers`](crate::Context::set_host_headers)) supplies
/// User-Agent and Cookie unless the request already sets them.
fn host_execute(vm: &mut Vm, request: JValue, call: JValue) -> R {
    let RequestData {
        url,
        method,
        mut headers,
        body,
        ..
    } = request_data(vm, request)?;
    let url = okhttp_url_encode(&url);
    crate::vm::native::keiyoushi::check_network_url(vm, &url)?;
    let followed = vm.followed.take();
    let mut resp = match followed {
        Some((target, resp)) if same_url(&target, &url) => resp,
        _ => {
            let client = match payload(vm, call) {
                Some(Native::Call { client, .. }) => *client,
                _ => JValue::Null,
            };
            let own_jar = matches!(
                payload(vm, client),
                Some(Native::OkHttpClient { config, .. }) if !config.cookie_jar.is_null_ref()
            );
            add_host_headers(vm, &url, &mut headers);
            let (body, media_type) = body_parts(vm, body)?;
            if let Some(media_type) = media_type {
                set_header(&mut headers, "Content-Type", media_type);
            }
            let Some(http) = vm.http.clone() else {
                return Err(uoe(vm, "no HTTP client registered for this SourceEngine"));
            };
            debug!("DBG HOST fetch {method} {url} hdrs={}", headers.len());
            http(&crate::vm::native::keiyoushi::HttpData {
                url: url.clone(),
                method,
                headers,
                body,
                use_cookie_store: !own_jar,
            })
        }
    };
    if resp.code == 0 {
        // The host could not connect.
        return Err(ioe(vm, resp.message));
    }
    let target = canonical_http_url(&resp.final_url, false).filter(|target| !same_url(target, &url));
    if let Some(target) = target {
        resp.final_url = String::new();
        let hop = HttpResp {
            code: 302,
            message: "Found".into(),
            headers: vec![("Location".into(), target.clone())],
            body: Some(Vec::new()),
            final_url: String::new(),
        };
        vm.followed = Some((target, std::mem::replace(&mut resp, hop)));
    }
    let data = ResponseData {
        code: resp.code,
        message: resp.message,
        headers: resp.headers,
        body: resp.body,
        links: ResponseLinks::default(),
    };
    response_alloc(vm, data, request)
}

// ---------------------------------------------------------------------------
// Response links
// ---------------------------------------------------------------------------

fn response_link(vm: &mut Vm, response: JValue, pick: fn(&ResponseLinks) -> JValue) -> R {
    match payload(vm, response) {
        Some(Native::Response { links, .. }) => Ok(pick(links)),
        _ => Err(npe(vm)),
    }
}

fn response_cache_response(vm: &mut Vm, args: &[JValue]) -> R {
    response_link(vm, args[0], |links| links.cache)
}

fn response_network_response(vm: &mut Vm, args: &[JValue]) -> R {
    response_link(vm, args[0], |links| links.network)
}

fn response_cache_control(vm: &mut Vm, args: &[JValue]) -> R {
    let control = match payload(vm, args[0]) {
        Some(Native::Response { headers, .. }) => CacheControl::parse(headers),
        _ => return Err(npe(vm)),
    };
    alloc(vm, "Lokhttp3/CacheControl;", Native::CacheControl(Box::new(control)))
}

const CLIENT: &str = "Lokhttp3/OkHttpClient;";
const BUILDER: &str = "Lokhttp3/OkHttpClient$Builder;";
const CHAIN: &str = "Lokhttp3/Interceptor$Chain;";

pub(crate) const CALL_TABLE: &[NativeEntry] = &[
    ne!(CLIENT, "newCall", "(Lokhttp3/Request;)Lokhttp3/Call;", true, okhttp_client_new_call),
    ne!(CLIENT, "cache", "()Lokhttp3/Cache;", true, client_cache),
    ne!(CLIENT, "cookieJar", "()Lokhttp3/CookieJar;", true, client_cookie_jar),
    ne!(CLIENT, "followRedirects", "()Z", true, client_follow_redirects),
    ne!(CLIENT, "networkInterceptors", "()Ljava/util/List;", true, client_network_interceptors),
    ne!(BUILDER, "cache", "(Lokhttp3/Cache;)Lokhttp3/OkHttpClient$Builder;", true, builder_cache),
    ne!(BUILDER, "cookieJar", "(Lokhttp3/CookieJar;)Lokhttp3/OkHttpClient$Builder;", true, builder_cookie_jar),
    ne!(BUILDER, "authenticator", "(Lokhttp3/Authenticator;)Lokhttp3/OkHttpClient$Builder;", true, builder_authenticator),
    ne!(BUILDER, "followRedirects", "(Z)Lokhttp3/OkHttpClient$Builder;", true, builder_follow_redirects),
    ne!(BUILDER, "followSslRedirects", "(Z)Lokhttp3/OkHttpClient$Builder;", true, builder_follow_ssl_redirects),
    ne!(CALL, "execute", "()Lokhttp3/Response;", true, okhttp_call_execute),
    ne!(CALL, "enqueue", "(Lokhttp3/Callback;)V", true, okhttp_call_enqueue),
    ne!(CALL, "request", "()Lokhttp3/Request;", true, call_request),
    ne!(CHAIN, "request", "()Lokhttp3/Request;", true, chain_request),
    ne!(CHAIN, "proceed", "(Lokhttp3/Request;)Lokhttp3/Response;", true, chain_proceed),
    ne!(CHAIN, "call", "()Lokhttp3/Call;", true, chain_call),
    ne!(CHAIN, "connection", "()Lokhttp3/Connection;", true, chain_connection),
    ne!(CACHE, "<init>", "(Ljava/io/File;J)V", true, cache_init),
    ne!(CACHE, "close", "()V", true, cache_close),
    ne!(CACHE, "delete", "()V", true, cache_delete),
    ne!(CACHE, "evictAll", "()V", true, cache_evict_all),
    ne!(CACHE, "flush", "()V", true, cache_flush),
    ne!(CACHE, "size", "()J", true, cache_size),
    ne!(CACHE, "maxSize", "()J", true, cache_max_size),
    ne!("Lokhttp3/Response;", "cacheResponse", "()Lokhttp3/Response;", true, response_cache_response),
    ne!("Lokhttp3/Response;", "networkResponse", "()Lokhttp3/Response;", true, response_network_response),
    ne!("Lokhttp3/Response;", "cacheControl", "()Lokhttp3/CacheControl;", true, response_cache_control),
];
