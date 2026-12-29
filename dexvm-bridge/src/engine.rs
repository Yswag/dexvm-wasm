//! Engine registry + the `op` table.

use dexvm::keiyoushi::{
    Chapter, DialogInfo, FilterDef, FilterKind, FilterState, FilterValue, CookieStore, HttpData, HttpResp,
    Keiyoushi, Manga, PageRef, SortState, Source,
};
use dexvm::vm::error::JvmError;
use dexvm::vm::object::{Native, PreferenceValue};
use dexvm::vm::value::JValue;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;

type R<T> = Result<T, Value>;

fn err(kind: &str, msg: impl Into<String>) -> Value {
    json!({"kind": kind, "message": msg.into()})
}

struct Engine {
    k: Keiyoushi,
    sources: Option<Vec<Source>>,
    pref_screens: HashMap<i64, u32>,
    manifest_nsfw: Option<bool>,
}

#[derive(Clone, Debug, Default)]
struct Captured {
    url: String,
    method: String,
    headers: Vec<(String, String)>,
}

thread_local! {
    static ENGINES: RefCell<Vec<Option<Engine>>> = const { RefCell::new(Vec::new()) };
    static CAPTURE: RefCell<Option<Captured>> = const { RefCell::new(None) };
    static LAST_HTTP_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    static LAST_CONTENT_TYPE: RefCell<Option<String>> = const { RefCell::new(None) };
    // Image CDNs in front of some sites reject requests without a Referer;
    // mihon's own client ends up sending one. While an image op is running we
    // fill it in when the extension's request does not.
    static DEFAULT_REFERER: RefCell<Option<String>> = const { RefCell::new(None) };
    // The jar as the WebView pages last saw it.
    static PAGE_COOKIES: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
}

// ---------------------------------------------------------------------------
// HTTP plumbing
// ---------------------------------------------------------------------------

/// The callback handed to `Keiyoushi::set_http`. Synchronous by construction:
/// the host import does a synchronous XHR under the hood.
fn on_http(req: &HttpData) -> HttpResp {
    let mut req = req.clone();
    let has_referer = req
        .headers
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case("referer") && !v.is_empty());
    if !has_referer {
        let referer = DEFAULT_REFERER.with(|c| c.borrow().clone());
        if let Some(r) = referer {
            // Some sources compute the Referer from a Page field that is empty
            // in the headless flow; replace the empty header, don't append.
            req.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("referer"));
            req.headers.push(("Referer".to_string(), r));
        }
    }
    // Merge jar cookies with any request-specified Cookie header (preserving
    // extension-set pairs while still injecting host-seeded cookies such as
    // cf_clearance; see COMPAT.md for comparison with OkHttp BridgeInterceptor).
    let existing_cookie: String = req
        .headers
        .iter()
        .filter(|(k, v)| k.eq_ignore_ascii_case("cookie") && !v.is_empty())
        .map(|(_, v)| v.trim())
        .collect::<Vec<_>>()
        .join("; ");
    if !req.use_cookie_store {
        // The client's own CookieJar has already filled in the header.
    } else if existing_cookie.is_empty() {
        if let Some(cookie) = crate::cookies::cookie_header(&req.url) {
            req.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("cookie"));
            req.headers.push(("Cookie".to_string(), cookie));
        }
    } else if let Some(merged) = crate::cookies::merge_cookie_header(&existing_cookie, &req.url) {
        req.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("cookie"));
        req.headers.push(("Cookie".to_string(), merged));
    }
    let req = &req;
    if CAPTURE.with(|c| c.borrow().is_some()) {
        CAPTURE.with(|c| {
            *c.borrow_mut() = Some(Captured {
                url: req.url.clone(),
                method: req.method.clone(),
                headers: req.headers.clone(),
            })
        });
        // A capture run only wants the outgoing request; answer with an empty
        // 200 so the chain unwinds without touching the network.
        return HttpResp {
            code: 200,
            message: "OK".into(),
            headers: Vec::new(),
            body: Some(Vec::new()),
            final_url: String::new(),
        };
    }
    match crate::host::http_call(req) {
        Ok(r) => {
            // After a redirect these are the headers of the last hop.
            let from = if r.final_url.is_empty() { &req.url } else { &r.final_url };
            for (k, v) in r.headers.iter().filter(|_| req.use_cookie_store) {
                if k.eq_ignore_ascii_case("set-cookie") {
                    crate::cookies::store_set_cookie(from, v);
                }
            }
            LAST_CONTENT_TYPE.with(|c| {
                *c.borrow_mut() = r
                    .header("content-type")
                    .map(|s| s.to_string())
            });
            r
        }
        Err(e) => {
            LAST_HTTP_ERROR.with(|c| *c.borrow_mut() = Some(e.clone()));
            HttpResp {
                code: 0,
                message: e,
                headers: Vec::new(),
                body: None,
                final_url: String::new(),
            }
        }
    }
}

/// The callback behind `Vm::webview`. On Android the page and OkHttp share one
/// cookie store. Here `create` carries the whole jar, later operations what has
/// changed since, and the page's `cookies` events are merged before the guest
/// sees anything else from the same batch.
fn on_webview(mut req: Value) -> Result<Value, String> {
    let op = s(&req, "op");
    let jar = crate::cookies::export_detailed();
    if !matches!(op.as_str(), "wait" | "destroy") {
        let mut changes = PAGE_COOKIES.with(|c| crate::cookies::changes(&c.borrow(), &jar));
        if op == "create" {
            // Pages share a persistent store, so what an earlier page got and
            // the jar has since lost still has to be deleted there.
            changes.retain(|change| change["expires"] == 0);
            changes.extend(jar.iter().cloned());
        }
        if op == "create" || !changes.is_empty() {
            req["cookies"] = json!(changes);
        }
        let reply = crate::host::webview_call(&req)?;
        PAGE_COOKIES.with(|c| *c.borrow_mut() = jar);
        return Ok(reply);
    }
    let mut reply = crate::host::webview_call(&req)?;
    if let Some(events) = reply.get_mut("events").and_then(|e| e.as_array_mut()) {
        events.retain(|event| {
            let is_cookies = event["type"] == "cookies";
            if is_cookies {
                crate::cookies::import(&event["cookies"]);
            }
            !is_cookies
        });
        // What the page itself wrote need not go back to it.
        let written = crate::cookies::changes(&jar, &crate::cookies::export_detailed());
        PAGE_COOKIES.with(|c| crate::cookies::apply_changes(&mut c.borrow_mut(), &written));
    }
    Ok(reply)
}

fn take_http_error() -> Option<String> {
    LAST_HTTP_ERROR.with(|c| c.borrow_mut().take())
}

fn java_err(k: &mut Keiyoushi, e: JvmError) -> Value {
    let msg = k.describe_error(&e);
    let kind = match &e {
        JvmError::Uncaught(_) => "java",
        JvmError::Resolution(_) | JvmError::Decode(_) => "vm",
        JvmError::BudgetExceeded => "budget",
        JvmError::StackOverflow => "stack",
        JvmError::Exit(_) => "exit",
        JvmError::Fatal(_) => "fatal",
    };
    let mut v = err(kind, msg);
    if matches!(e, JvmError::Uncaught(_)) {
        if let Some(stack) = k.take_java_stack() {
            v["javaStack"] = json!(stack);
        }
    } else {
        let _ = k.take_java_stack();
    }
    if let Some(net) = take_http_error() {
        v["message"] = json!(format!("{} (network: {})", v["message"].as_str().unwrap_or(""), net));
        v["httpError"] = json!(net);
    }
    v
}

fn e_arg(k: &mut Keiyoushi, e: JvmError) -> Value {
    java_err(k, e)
}

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------

fn handle_of(req: &Value) -> R<u32> {
    req.get("handle")
        .and_then(|h| h.as_u64())
        .map(|h| h as u32)
        .ok_or_else(|| err("bad_args", "missing \"handle\""))
}

fn with_engine<T>(h: u32, f: impl FnOnce(&mut Engine) -> R<T>) -> R<T> {
    ENGINES.with(|e| {
        let mut v = e.borrow_mut();
        match v.get_mut(h as usize).and_then(|x| x.as_mut()) {
            Some(eng) => {
                eng.k.ctx().vm().budget = dexvm::vm::OP_BUDGET;
                let result = f(eng);
                eng.k.ctx().vm().finish_main_loop();
                let sources = eng.sources.iter().flatten().map(Source::inst);
                let held: Vec<u32> = sources.chain(eng.pref_screens.values().copied()).collect();
                eng.k.gc_if_large(&held);
                result
            }
            None => Err(err("not_found", format!("no engine for handle {h}"))),
        }
    })
}

fn sources_of(e: &mut Engine) -> R<Vec<Source>> {
    if e.sources.is_none() {
        match e.k.sources() {
            Ok(s) => e.sources = Some(s),
            Err(er) => return Err(e_arg(&mut e.k, er)),
        }
    }
    Ok(e.sources.clone().unwrap_or_default())
}

fn id_arg(req: &Value) -> i64 {
    match req.get("sourceId") {
        Some(Value::String(s)) => s.parse::<i64>().unwrap_or(-1),
        Some(v) => v.as_i64().unwrap_or(-1),
        None => -1,
    }
}

fn source_by_id(e: &mut Engine, id: i64) -> R<Source> {
    let srcs = sources_of(e)?;
    for s in srcs {
        if let Ok(sid) = e.k.source_id(&s) {
            if sid == id {
                return Ok(s);
            }
        }
    }
    Err(err("not_found", format!("no source with id {id}")))
}

fn str_of_opt(k: &mut Keiyoushi, v: JValue) -> Option<String> {
    k.ctx().vm().str_of_jvalue(v)
}

fn memo_from(v: &Value) -> Option<String> {
    match v.get("memo") {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(obj @ Value::Object(_)) => Some(obj.to_string()),
        _ => None,
    }
}

fn manga_json(m: &Manga) -> Value {
    let mut v = json!({
        "title": m.title,
        "author": m.author,
        "artist": m.artist,
        "description": m.description,
        "genre": m.genre,
        "status": m.status,
        "thumbnailUrl": m.thumbnail_url,
        "url": m.url,
        "updateStrategy": m.update_strategy.as_deref().unwrap_or("ALWAYS_UPDATE"),
    });
    if let Some(memo) = &m.memo {
        v["memo"] = json!(memo);
    }
    v
}

fn manga_from(v: &Value) -> Manga {
    Manga {
        title: s(v, "title"),
        author: s(v, "author"),
        artist: s(v, "artist"),
        description: s(v, "description"),
        genre: s(v, "genre"),
        status: v.get("status").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
        thumbnail_url: s(v, "thumbnailUrl"),
        url: s(v, "url"),
        update_strategy: v
            .get("updateStrategy")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string()),
        memo: memo_from(v),
    }
}

fn chapter_json(c: &Chapter) -> Value {
    let mut v = json!({
        "name": c.name,
        "url": c.url,
        "dateUpload": c.date_upload,
        "scanlator": c.scanlator,
        "chapterNumber": c.chapter_number,
    });
    if let Some(memo) = &c.memo {
        v["memo"] = json!(memo);
    }
    v
}

fn chapter_from(v: &Value) -> Chapter {
    Chapter {
        name: s(v, "name"),
        url: s(v, "url"),
        date_upload: v.get("dateUpload").and_then(|x| x.as_i64()).unwrap_or(0),
        scanlator: s(v, "scanlator"),
        chapter_number: v
            .get("chapterNumber")
            .and_then(|x| x.as_f64())
            .map(|x| x as f32)
            .unwrap_or(-1.0),
        memo: memo_from(v),
    }
}

fn page_json(p: &PageRef) -> Value {
    json!({
        "index": p.index,
        "name": p.name,
        "url": p.url,
        "imageUrl": p.image_url,
    })
}

fn page_from(v: &Value) -> PageRef {
    PageRef {
        index: v.get("index").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
        name: s(v, "name"),
        url: s(v, "url"),
        image_url: s(v, "imageUrl"),
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string()
}

fn pages_json(p: &dexvm::keiyoushi::MangaPages) -> Value {
    json!({
        "mangas": p.mangas.iter().map(manga_json).collect::<Vec<_>>(),
        "hasNextPage": p.has_next,
    })
}

fn filter_kind_str(k: FilterKind) -> &'static str {
    match k {
        FilterKind::Plain => "plain",
        FilterKind::Header => "header",
        FilterKind::Separator => "separator",
        FilterKind::Text => "text",
        FilterKind::Select => "select",
        FilterKind::CheckBox => "checkbox",
        FilterKind::TriState => "tristate",
        FilterKind::Group => "group",
        FilterKind::Sort => "sort",
    }
}

fn filter_value_json(v: &FilterValue) -> Value {
    match v {
        FilterValue::None | FilterValue::Group(_) => Value::Null,
        FilterValue::Index(i) => json!(i),
        FilterValue::Bool(b) => json!(b),
        FilterValue::Text(t) => json!(t),
        FilterValue::Sort(Some(s)) => json!({
            "index": s.index,
            "ascending": s.ascending,
        }),
        FilterValue::Sort(None) => Value::Null,
    }
}

fn filter_json(f: &FilterDef) -> Value {
    let mut obj = json!({
        "kind": filter_kind_str(f.kind),
        "name": f.name,
        "state": filter_value_json(&f.state),
        "options": f.options,
    });
    if f.kind == FilterKind::Group {
        obj["children"] = Value::Array(f.children.iter().map(filter_json).collect());
    }
    obj
}

fn parse_filter_states(arr: &[Value]) -> Vec<FilterState> {
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let name = s(item, "name");
        let state = if let Some(children) = item.get("children").and_then(|c| c.as_array()) {
            FilterValue::Group(parse_filter_states(children))
        } else {
            match item.get("state") {
                Some(Value::Bool(b)) => FilterValue::Bool(*b),
                Some(Value::Number(n)) => FilterValue::Index(n.as_i64().unwrap_or(0) as i32),
                Some(Value::String(t)) => FilterValue::Text(t.clone()),
                Some(Value::Object(obj)) => FilterValue::Sort(Some(SortState {
                    index: obj.get("index").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
                    ascending: obj
                        .get("ascending")
                        .and_then(|x| x.as_bool())
                        .unwrap_or(false),
                })),
                Some(Value::Array(children)) => FilterValue::Group(parse_filter_states(children)),
                Some(Value::Null) => {
                    if item.get("kind").and_then(|k| k.as_str()) == Some("sort") {
                        FilterValue::Sort(None)
                    } else {
                        FilterValue::None
                    }
                }
                None => FilterValue::None,
            }
        };
        out.push(FilterState { name, state });
    }
    out
}

fn filters_from(v: &Value) -> Vec<FilterState> {
    v.get("filters")
        .and_then(|f| f.as_array())
        .map(|arr| parse_filter_states(arr))
        .unwrap_or_default()
}

fn page_obj(k: &mut Keiyoushi, p: &PageRef) -> Result<JValue, JvmError> {
    let cid = k
        .ctx()
        .vm()
        .ensure_class_by_desc("Leu/kanade/tachiyomi/source/model/Page;")?;
    let id = k.ctx().vm().arena.alloc(
        cid,
        Vec::new(),
        Some(Native::SPPage {
            index: p.index,
            name: p.name.clone(),
            url: p.url.clone(),
            image_url: p.image_url.clone(),
        }),
    );
    Ok(JValue::Obj(id))
}

/// Runs `fetchImageUrl(page)` (the lazy image-URL step some sources need) and
/// falls back to the URL the page list already carried.
fn base_url_of(k: &mut Keiyoushi, src: &Source) -> Option<String> {
    k.ctx()
        .invoke_on(src.inst(), "getBaseUrl", "()Ljava/lang/String;", &[])
        .ok()
        .and_then(|v| str_of_opt(k, v))
        .filter(|s| !s.is_empty())
}

fn resolve_image_url(k: &mut Keiyoushi, src: &Source, p: &PageRef) -> String {
    // Mihon HttpSource: when page.imageUrl is already populated, use it directly
    // without calling getImageUrl / fetchImageUrl.
    if !p.image_url.is_empty() {
        return p.image_url.clone();
    }
    const GET_IMG_CORO: &str =
        "(Leu/kanade/tachiyomi/source/model/Page;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;";
    const GET_IMG_SYNC: &str = "(Leu/kanade/tachiyomi/source/model/Page;)Ljava/lang/String;";
    if k.has_dex_method(src, "getImageUrl", GET_IMG_CORO)
        || k.has_dex_method(src, "getImageUrl", GET_IMG_SYNC)
    {
        if let Some(s) = k.try_get_image_url(src, p) {
            return s;
        }
        return p.image_url.clone();
    }
    if let Ok(pj) = page_obj(k, p) {
        let sig = "(Leu/kanade/tachiyomi/source/model/Page;)Lrx/Observable;";
        if let Ok(v) = k.ctx().invoke_on(src.inst(), "fetchImageUrl", sig, &[pj]) {
            if let Some(Native::RxObservable {
                values, error, ..
            }) = k.ctx().vm().payload_of(v)
            {
                if matches!(error, JValue::Null) {
                    if let Some(first) = values.first().copied() {
                        if let Some(s) = str_of_opt(k, first) {
                            if !s.is_empty() {
                                return s;
                            }
                        }
                    }
                }
            }
        }
    }
    p.image_url.clone()
}

/// Builds the request via the extension's own `getImageRequest(page)` and
/// executes it through its client, so per-page headers (Referer, Accept, …)
/// and image interceptors run exactly like in Mihon.
fn image_response(
    k: &mut Keiyoushi,
    src: &Source,
    p: &PageRef,
    url: &str,
) -> Result<JValue, JvmError> {
    let mut resolved = p.clone();
    if resolved.image_url.is_empty() && !url.is_empty() {
        resolved.image_url = url.to_string();
    }
    let pj = page_obj(k, &resolved)?;
    // 1.6 sources override `getImageRequest(Page)`; older ones (and many
    // HttpSource subclasses like MangaDex) override `imageRequest(Page)`.
    let req = match k.ctx().invoke_on(
        src.inst(),
        "getImageRequest",
        "(Leu/kanade/tachiyomi/source/model/Page;)Lokhttp3/Request;",
        &[pj],
    ) {
        Ok(r) => {
            if request_headers(k, r).map_or(true, |h| h.is_empty()) {
                match k.ctx().invoke_on(
                    src.inst(),
                    "imageRequest",
                    "(Leu/kanade/tachiyomi/source/model/Page;)Lokhttp3/Request;",
                    &[pj],
                ) {
                    Ok(r2) if request_headers(k, r2).is_some_and(|h| !h.is_empty()) => r2,
                    _ => r,
                }
            } else {
                r
            }
        }
        Err(_) => match k.ctx().invoke_on(
            src.inst(),
            "imageRequest",
            "(Leu/kanade/tachiyomi/source/model/Page;)Lokhttp3/Request;",
            &[pj],
        ) {
            Ok(r2) => r2,
            Err(e) => {
                log::debug!("bridge: getImageRequest/imageRequest failed ({e}); falling back to GET(url, source.headers)");
                let headers = k.source_headers(src).unwrap_or_default();
                let cid = k.ctx().vm().ensure_class_by_desc("Lokhttp3/Request;")?;
                let inst = k.ctx().vm().arena.alloc(
                    cid,
                    Vec::new(),
                    Some(Native::Request {
                        url: url.to_string(),
                        method: "GET".to_string(),
                        headers,
                        body: None,
                        tags: Vec::new(),
                    }),
                );
                JValue::Obj(inst)
            }
        },
    };
    if log::log_enabled!(log::Level::Debug) {
        if let Some(Native::Request {
            url: ru,
            method: rm,
            headers: rh,
            ..
        }) = k.ctx().vm().payload_of(req)
        {
            log::debug!("bridge: getImageRequest -> {rm} {ru} headers={rh:?}");
        }
    }
    let client = k
        .ctx()
        .invoke_on(src.inst(), "getClient", "()Lokhttp3/OkHttpClient;", &[])
        .map_err(|e| {
            log::debug!("bridge: image getClient failed: {e}");
            e
        })?;
    let call = k
        .ctx()
        .invoke_on(
            client.as_obj(),
            "newCall",
            "(Lokhttp3/Request;)Lokhttp3/Call;",
            &[req],
        )
        .map_err(|e| {
            log::debug!("bridge: image newCall failed: {e}");
            e
        })?;
    // Mihon fetches page images with `newCachelessCallWithProgress`.
    if let JValue::Obj(id) = call {
        if let Some(Native::Call { cacheless, .. }) =
            k.ctx().vm().arena.objects[id as usize].native.as_mut()
        {
            *cacheless = true;
        }
    }
    k.ctx()
        .invoke_on(call.as_obj(), "execute", "()Lokhttp3/Response;", &[])
        .map_err(|e| {
            log::debug!("bridge: image execute failed: {e}");
            e
        })
}

fn request_headers(k: &mut Keiyoushi, req: JValue) -> Option<Vec<(String, String)>> {
    match k.ctx().vm().payload_of(req) {
        Some(Native::Request { headers, .. }) => Some(headers.clone()),
        _ => None,
    }
}

fn response_bytes(k: &mut Keiyoushi, resp: JValue) -> Result<Vec<u8>, String> {
    match k.ctx().vm().payload_of(resp) {
        Some(Native::Response { code, .. }) if !(200..300).contains(&code) => {
            Err(format!("uncaught eu.kanade.tachiyomi.network.HttpException: HTTP {code}"))
        }
        Some(Native::Response { body: Some(b), .. }) => Ok(b.clone()),
        Some(Native::Response { body: None, .. }) => Ok(Vec::new()),
        _ => Err("image request did not yield a Response payload".to_string()),
    }
}

fn response_content_type(k: &mut Keiyoushi, resp: JValue) -> Option<String> {
    match k.ctx().vm().payload_of(resp) {
        Some(Native::Response { headers, .. }) => headers
            .iter()
            .rev()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
            .map(|(_, value)| value.split(';').next().unwrap_or("").trim().to_string())
            .filter(|s| !s.is_empty()),
        _ => None,
    }
}


fn preference_value(v: &Value) -> PreferenceValue {
    match v {
        Value::Bool(b) => PreferenceValue::Bool(*b),
        Value::String(s) => PreferenceValue::String(s.clone()),
        Value::Array(arr) => PreferenceValue::StringSet(
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect(),
        ),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if i >= i32::MIN as i64 && i <= i32::MAX as i64 {
                    PreferenceValue::Int(i as i32)
                } else {
                    PreferenceValue::Long(i)
                }
            } else {
                PreferenceValue::Float(n.as_f64().unwrap_or(0.0) as f32)
            }
        }
        _ => PreferenceValue::String(String::new()),
    }
}

fn preference_json(v: &PreferenceValue) -> Value {
    match v {
        PreferenceValue::Bool(b) => json!(b),
        PreferenceValue::String(s) => json!(s),
        PreferenceValue::Int(i) => json!(i),
        PreferenceValue::Long(l) => json!(l),
        PreferenceValue::Float(f) => json!(f),
        PreferenceValue::StringSet(items) => json!(items),
    }
}

fn setting_json(k: &mut Keiyoushi, d: &dexvm::context::SettingDefinition) -> Value {
    let default = match d.default_value {
        JValue::Int(i) => json!(i),
        JValue::Long(l) => json!(l),
        JValue::Float(f) => json!(f),
        JValue::Double(f) => json!(f),
        JValue::Obj(id) => match k.string_of(id) {
            Some(s) => json!(s),
            None => Value::Null,
        },
        JValue::Null => Value::Null,
    };
    let mut obj = json!({
        "key": d.key,
        "title": d.title,
        "summary": d.summary,
        "defaultValue": default,
        "enabled": d.enabled,
        "visible": d.visible,
        "kind": d.kind,
        "entries": d.entries,
        "entryValues": d.entry_values,
        "defaultText": d.default_text,
        "defaultValues": d.default_values,
        "children": d.children.iter().map(|c| setting_json(k, c)).collect::<Vec<_>>(),
    });
    if d.clickable {
        obj["clickable"] = json!(true);
    }
    obj
}

fn dialog_json(d: &DialogInfo) -> Value {
    json!({
        "id": d.id.to_string(),
        "title": d.title,
        "message": d.message,
        "fields": d.fields.iter().map(|f| json!({
            "id": f.id.to_string(),
            "hint": f.hint,
            "text": f.text,
            "password": f.password,
        })).collect::<Vec<_>>(),
        "buttons": d.buttons.iter().map(|b| json!({
            "which": b.which,
            "text": b.text,
        })).collect::<Vec<_>>(),
    })
}


// --- op wrappers -----------------------------------------------------------
// Modern (1.6-era) extensions override the suspend/coroutine entry points and
// leave the Rx request/parse pair as stubs, while older ones do the opposite.
// Try the upstream path first, then the coroutine path; report the first error
// if both fail (it is usually the informative one).

fn both(k: &mut Keiyoushi, first: JvmError, second: JvmError) -> String {
    let a = k.describe_error(&first);
    let b = k.describe_error(&second);
    format!("{a}  [fallback: {b}]")
}

fn do_popular(e: &mut Engine, src: &Source, page: i32) -> Result<dexvm::keiyoushi::MangaPages, String> {
    if e.k.has_get_popular(src) {
        return e
            .k
            .popular_coro(src, page)
            .map_err(|er| e.k.describe_error(&er));
    }
    e.k.popular(src, page).map_err(|er| e.k.describe_error(&er))
}

fn do_latest(e: &mut Engine, src: &Source, page: i32) -> Result<dexvm::keiyoushi::MangaPages, String> {
    if e.k.has_get_latest(src) {
        return e
            .k
            .latest_coro(src, page)
            .map_err(|er| e.k.describe_error(&er));
    }
    e.k.latest(src, page).map_err(|er| e.k.describe_error(&er))
}

fn do_search(
    e: &mut Engine,
    src: &Source,
    page: i32,
    query: &str,
    filters: &[FilterState],
) -> Result<dexvm::keiyoushi::MangaPages, String> {
    if e.k.has_get_search(src) {
        return e
            .k
            .search_coro(src, page, query, filters)
            .map_err(|er| e.k.describe_error(&er));
    }
    e.k.search(src, page, query, filters)
        .map_err(|er| e.k.describe_error(&er))
}

fn do_details(e: &mut Engine, src: &Source, m: &Manga) -> Result<Manga, String> {
    if e.k.has_manga_update(src) {
        return e
            .k
            .manga_update_details(src, m)
            .map_err(|er| e.k.describe_error(&er));
    }
    match e.k.manga_details(src, m) {
        Ok(v) => Ok(v),
        Err(first) => match e.k.manga_update_details(src, m) {
            Ok(v) => Ok(v),
            Err(second) => Err(both(&mut e.k, first, second)),
        },
    }
}

fn do_chapters(e: &mut Engine, src: &Source, m: &Manga) -> Result<Vec<Chapter>, String> {
    if e.k.has_manga_update(src) {
        return e
            .k
            .manga_update_chapters(src, m)
            .map_err(|er| e.k.describe_error(&er));
    }
    match e.k.chapters(src, m) {
        Ok(v) => Ok(v),
        Err(first) => match e.k.manga_update_chapters(src, m) {
            Ok(v) => Ok(v),
            Err(second) => Err(both(&mut e.k, first, second)),
        },
    }
}

fn do_pages(e: &mut Engine, src: &Source, c: &Chapter) -> Result<Vec<PageRef>, String> {
    if e.k.has_get_pages(src) {
        return e
            .k
            .pages_coro(src, c)
            .map_err(|er| e.k.describe_error(&er));
    }
    e.k.pages(src, c).map_err(|er| e.k.describe_error(&er))
}

/// Attaches the last host HTTP error (if any) to a message.
fn fail(e: &mut Engine, kind: &str, msg: String) -> Value {
    let mut v = err(kind, msg);
    if kind == "java" {
        if let Some(stack) = e.k.take_java_stack() {
            v["javaStack"] = json!(stack);
        }
    } else {
        let _ = e.k.take_java_stack();
    }
    if let Some(net) = take_http_error() {
        v["message"] = json!(format!("{} (network: {})", v["message"].as_str().unwrap_or(""), net));
        v["httpError"] = json!(net);
    }
    v
}

// ---------------------------------------------------------------------------
// dispatch
// ---------------------------------------------------------------------------

pub fn dispatch(op: &str, req: &Value) -> R<Value> {
    match op {
        "open" => op_open(req),
        "cookies" => op_cookies(req),
        _ => {
            let h = handle_of(req)?;
            match op {
                "sources" => with_engine(h, |e| {
                    let srcs = sources_of(e)?;
                    let nsfw = e.manifest_nsfw;
                    Ok(sources_json(&mut e.k, &srcs, nsfw))
                }),
                "icon" => with_engine(h, |e| op_icon(e)),
                "homeUrl" => with_engine(h, |e| op_home_url(e, req)),
                "mangaUrl" => with_engine(h, |e| op_manga_url(e, req)),
                "chapterUrl" => with_engine(h, |e| op_chapter_url(e, req)),
                "resolveUri" => with_engine(h, |e| op_resolve_uri(e, req)),
                "headers" => with_engine(h, |e| op_headers(e, req)),
                "popular" | "latest" => with_engine(h, |e| op_list(e, req, op)),
                "filters" => with_engine(h, |e| op_filters(e, req)),
                "search" => with_engine(h, |e| op_search(e, req)),
                "details" => with_engine(h, |e| op_details(e, req)),
                "chapters" => with_engine(h, |e| op_chapters(e, req)),
                "mangaUpdate" => with_engine(h, |e| op_manga_update(e, req)),
                "pages" => with_engine(h, |e| op_pages(e, req)),
                "imageUrl" => with_engine(h, |e| op_image_url(e, req)),
                "imageRequest" => with_engine(h, |e| op_image_request(e, req)),
                "fetchImage" => with_engine(h, |e| op_fetch_image(e, req)),
                "preferences" => with_engine(h, |e| op_preferences(e, req)),
                "clickPreference" => with_engine(h, |e| op_click_preference(e, req)),
                "dialogAction" => with_engine(h, |e| op_dialog_action(e, req)),
                "setPreference" => with_engine(h, |e| op_set_preference(e, req)),
                "exportPrefs" => with_engine(h, |e| op_export_prefs(e)),
                "runPending" => with_engine(h, |e| op_run_pending(e, req)),
                "close" => op_close(h),
                "debug" => with_engine(h, |e| {
                    let desc = s(req, "class");
                    let loc = e.k.ctx().vm().class_location(&desc);
                    let cid = e.k.ctx().vm().ensure_class_by_desc(&desc).ok();
                    let mut info = serde_json::Map::new();
                    info.insert("location".into(), json!(loc));
                    if let Some(cid) = cid {
                        let vm = e.k.ctx().vm();
                        let c = &vm.classes[cid as usize];
                        info.insert("cid".into(), json!(cid));
                        info.insert("descriptor".into(), json!(vm.str_of(c.descriptor)));
                        info.insert("superclass".into(), json!(vm.str_of(c.superclass.unwrap_or(0))));
                        info.insert("methods".into(), json!(c.methods.len()));
                    }
                    info.insert("classes_loaded".into(), json!(e.k.ctx().vm().classes.len()));
                    info.insert("dexes".into(), json!(e.k.ctx().vm().dexes.len()));
                    Ok(Value::Object(info))
                }),
                other => Err(err("bad_args", format!("unknown op {other}"))),
            }
        }
    }
}

/// Cookie-jar access for the host (and for Vesper's WebView challenge flow).
///
/// `{op:"cookies"}` returns the whole jar; `get` returns one host's header;
/// `set` takes `[[host, name, value], ...]` (or an `import` object shaped like
/// the export); `clear` empties it.
fn op_cookies(req: &Value) -> R<Value> {
    if req.get("clear").and_then(|v| v.as_bool()).unwrap_or(false) {
        crate::cookies::clear();
    }
    if let Some(set) = req.get("set").and_then(|v| v.as_array()) {
        for item in set {
            let Some(arr) = item.as_array() else { continue };
            if arr.len() < 3 {
                continue;
            }
            let host = arr[0].as_str().unwrap_or_default();
            let name = arr[1].as_str().unwrap_or_default();
            let value = arr[2].as_str().unwrap_or_default();
            if !host.is_empty() && !name.is_empty() {
                crate::cookies::set_cookie_pair(host, name, value);
            }
        }
    }
    if let Some(import) = req.get("import") {
        crate::cookies::import(import);
    }
    if let Some(url) = req.get("get").and_then(|v| v.as_str()) {
        return Ok(json!({ "cookie": crate::cookies::cookie_header(url) }));
    }
    let detailed = req
        .get("detailed")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if detailed {
        Ok(json!({ "cookies": crate::cookies::export_detailed() }))
    } else {
        Ok(json!({ "cookies": crate::cookies::export() }))
    }
}

fn op_open(req: &Value) -> R<Value> {    use base64::Engine as _;
    let b64 = req
        .get("apkBase64")
        .and_then(|v| v.as_str())
        .ok_or_else(|| err("bad_args", "missing \"apkBase64\""))?;
    let data = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|e| err("bad_args", format!("apkBase64 is not valid base64: {e}")))?;
    crate::install_host_logger();
    // Optional per-open log level (0..4 = trace..error); default is warnings.
    if let Some(lvl) = req.get("logLevel").and_then(|v| v.as_u64()) {
        log::set_max_level(match lvl {
            0 => log::LevelFilter::Trace,
            1 => log::LevelFilter::Debug,
            2 => log::LevelFilter::Info,
            3 => log::LevelFilter::Warn,
            _ => log::LevelFilter::Error,
        });
    }
    let mut k = Keiyoushi::new(&data).map_err(|e| err("load", format!("cannot load extension: {e}")))?;
    k.set_http(on_http);
    k.ctx().vm().cookie_store = Some(CookieStore {
        load: std::rc::Rc::new(crate::cookies::cookie_pairs_for),
        save: std::rc::Rc::new(crate::cookies::set_cookie),
    });
    if crate::host::webview_available() {
        k.ctx().vm().webview = Some(std::rc::Rc::new(on_webview));
    }
    if let Some(ua) = req
        .get("defaultUserAgent")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        k.set_default_user_agent(Some(ua.to_string()));
    }
    // Bridge-side extras (Jsoup InputStream overload, quickjs replacement).
    if let Err(e) = k.ctx().register_natives(&[crate::shims::EXTRA_NATIVES]) {
        crate::host::log_line(3, &format!("dexvm-bridge: extra natives failed: {e}"));
    }

    if let Some(prefs) = req.get("prefs").and_then(|p| p.as_object()) {
        for (file, values) in prefs {
            let mut map: HashMap<String, PreferenceValue> = HashMap::new();
            if let Some(obj) = values.as_object() {
                for (key, val) in obj {
                    map.insert(key.clone(), preference_value(val));
                }
            }
            k.seed_preferences(file, &map);
        }
    }

    let manifest = k.manifest().ok();
    let manifest_nsfw = manifest.as_ref().and_then(derive_manifest_nsfw);
    let manifest_json = match &manifest {
        Some(m) => {
            let meta = &m.meta_data;
            json!({
                "packageId": m.package_id,
                "appName": m.app_name,
                "versionName": m.version_name,
                "versionCode": m.version_code,
                "minSdk": m.min_sdk,
                "targetSdk": m.target_sdk,
                "iconResourceId": m.icon_resource_id,
                "nsfw": manifest_nsfw,
                "contentWarning": meta.get("tachiyomix.contentWarning"),
                "extensionLib": meta.get("tachiyomix.extensionLib"),
                "sourceClass": meta.get("tachiyomi.extension.class"),
                "sourceFactory": meta.get("tachiyomi.extension.factory"),
                "metaData": meta,
            })
        }
        None => Value::Null,
    };

    let handle = ENGINES.with(|e| {
        let mut v = e.borrow_mut();
        v.push(Some(Engine {
            k,
            sources: None,
            pref_screens: HashMap::new(),
            manifest_nsfw,
        }));
        (v.len() - 1) as u32
    });

    Ok(json!({"handle": handle, "manifest": manifest_json}))
}

fn derive_manifest_nsfw(m: &dexvm::manifest::AppManifest) -> Option<bool> {
    if let Some(cw) = m.meta_data.get("tachiyomix.contentWarning") {
        let up = cw.trim().to_ascii_uppercase();
        if up == "0" || up.contains("SAFE") || up == "NONE" {
            return Some(false);
        }
        if up == "1" || up == "2" || up.contains("NSFW") || up.contains("MIXED") || up.contains("ADULT") {
            return Some(true);
        }
    }
    if let Some(v) = m.meta_data.get("tachiyomi.extension.nsfw") {
        let low = v.trim().to_ascii_lowercase();
        if low == "1" || low == "true" {
            return Some(true);
        }
        if low == "0" || low == "false" {
            return Some(false);
        }
    }
    None
}

fn sources_json(k: &mut Keiyoushi, srcs: &[Source], manifest_nsfw: Option<bool>) -> Value {
    let mut out = Vec::new();
    for src in srcs {
        let id = k.source_id(src).unwrap_or(-1);
        let name = k.source_name(src).unwrap_or_default();
        let lang = k.source_lang(src).unwrap_or_default();
        let supports_latest = k.supports_latest(src).unwrap_or(false);
        let configurable = k.is_configurable(src);
        let resolvable = k.is_resolvable(src);
        let base_url = k
            .ctx()
            .invoke_on(src.inst(), "getBaseUrl", "()Ljava/lang/String;", &[])
            .ok()
            .and_then(|v| str_of_opt(k, v))
            .unwrap_or_default();
        let home_url = k.home_url(src).unwrap_or_else(|_| base_url.clone());
        out.push(json!({
            // i64 source ids do not survive a JSON number round-trip through
            // JS doubles (they exceed 2^53), so they are sent as strings.
            "id": id.to_string(),
            "name": name,
            "lang": lang,
            "baseUrl": base_url,
            "homeUrl": home_url,
            "supportsLatest": supports_latest,
            "configurable": configurable,
            "resolvable": resolvable,
            "nsfw": manifest_nsfw,
        }));
    }
    Value::Array(out)
}

fn sniff_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else {
        "application/octet-stream"
    }
}

fn op_icon(e: &mut Engine) -> R<Value> {
    use base64::Engine as _;
    match e.k.app_icon() {
        Some(bytes) => {
            let mime = sniff_image_mime(&bytes);
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            Ok(json!({
                "bytes": bytes.len(),
                "mime": mime,
                "base64": b64,
            }))
        }
        None => Ok(Value::Null),
    }
}

fn op_home_url(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let src = source_by_id(e, id)?;
    match e.k.home_url(&src) {
        Ok(url) => Ok(json!({ "url": url })),
        Err(er) => Err(java_err(&mut e.k, er)),
    }
}

fn op_manga_url(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let manga = manga_from(req.get("manga").unwrap_or(&Value::Null));
    let src = source_by_id(e, id)?;
    match e.k.manga_url(&src, &manga) {
        Ok(url) => Ok(json!({ "url": url })),
        Err(er) => Err(java_err(&mut e.k, er)),
    }
}

fn op_chapter_url(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let chapter = chapter_from(req.get("chapter").unwrap_or(&Value::Null));
    let src = source_by_id(e, id)?;
    match e.k.chapter_url(&src, &chapter) {
        Ok(url) => Ok(json!({ "url": url })),
        Err(er) => Err(java_err(&mut e.k, er)),
    }
}

fn op_resolve_uri(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let uri = s(req, "uri");
    let src = source_by_id(e, id)?;
    if !e.k.is_resolvable(&src) {
        return Ok(json!({ "type": "unknown" }));
    }
    let kind = match e.k.uri_type(&src, &uri) {
        Ok(k) => k,
        Err(er) => return Err(java_err(&mut e.k, er)),
    };
    match kind.as_str() {
        "manga" => match e.k.resolve_manga(&src, &uri) {
            Ok(Some(m)) => Ok(json!({ "type": "manga", "manga": manga_json(&m) })),
            Ok(None) => Ok(json!({ "type": "manga", "manga": Value::Null })),
            Err(er) => Err(java_err(&mut e.k, er)),
        },
        "chapter" => match e.k.resolve_chapter(&src, &uri) {
            Ok(Some(c)) => Ok(json!({ "type": "chapter", "chapter": chapter_json(&c) })),
            Ok(None) => Ok(json!({ "type": "chapter", "chapter": Value::Null })),
            Err(er) => Err(java_err(&mut e.k, er)),
        },
        _ => Ok(json!({ "type": "unknown" })),
    }
}

fn op_list(e: &mut Engine, req: &Value, op: &str) -> R<Value> {
    let id = id_arg(req);
    let page = req.get("page").and_then(|v| v.as_i64()).unwrap_or(1) as i32;
    let src = source_by_id(e, id)?;
    let res = if op == "popular" {
        do_popular(e, &src, page)
    } else {
        do_latest(e, &src, page)
    };
    match res {
        Ok(p) => Ok(pages_json(&p)),
        Err(msg) => Err(fail(e, "java", msg)),
    }
}

fn op_filters(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let src = source_by_id(e, id)?;
    match e.k.filters(&src) {
        Ok(f) => Ok(Value::Array(f.iter().map(filter_json).collect())),
        Err(er) => Err(java_err(&mut e.k, er)),
    }
}

fn op_search(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let page = req.get("page").and_then(|v| v.as_i64()).unwrap_or(1) as i32;
    let query = s(req, "query");
    let filters = filters_from(req);
    let src = source_by_id(e, id)?;
    match do_search(e, &src, page, &query, &filters) {
        Ok(p) => Ok(pages_json(&p)),
        Err(msg) => Err(fail(e, "java", msg)),
    }
}

fn op_details(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let manga = manga_from(req.get("manga").unwrap_or(&Value::Null));
    let src = source_by_id(e, id)?;
    match do_details(e, &src, &manga) {
        Ok(m) => Ok(manga_json(&m)),
        Err(msg) => Err(fail(e, "java", msg)),
    }
}

fn op_chapters(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let manga = manga_from(req.get("manga").unwrap_or(&Value::Null));
    let src = source_by_id(e, id)?;
    match do_chapters(e, &src, &manga) {
        Ok(c) => Ok(Value::Array(c.iter().map(chapter_json).collect())),
        Err(msg) => Err(fail(e, "java", msg)),
    }
}

fn op_manga_update(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let manga = manga_from(req.get("manga").unwrap_or(&Value::Null));
    let existing_chapters: Vec<Chapter> = req
        .get("chapters")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().map(chapter_from).collect())
        .unwrap_or_default();
    let fetch_details = req
        .get("fetchDetails")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let fetch_chapters = req
        .get("fetchChapters")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    if !fetch_details && !fetch_chapters {
        return Err(err(
            "bad_args",
            "mangaUpdate requires fetchDetails or fetchChapters to be true",
        ));
    }
    let src = source_by_id(e, id)?;
    if e.k.has_manga_update(&src) {
        return match e.k.manga_update(
            &src,
            &manga,
            &existing_chapters,
            fetch_details,
            fetch_chapters,
        ) {
            Ok((m, chs)) => Ok(json!({
                "manga": manga_json(&m),
                "chapters": chs.iter().map(chapter_json).collect::<Vec<_>>(),
            })),
            Err(er) => Err(java_err(&mut e.k, er)),
        };
    }
    let updated_manga = if fetch_details {
        match do_details(e, &src, &manga) {
            Ok(m) => m,
            Err(msg) => return Err(fail(e, "java", msg)),
        }
    } else {
        manga
    };
    let updated_chapters = if fetch_chapters {
        match do_chapters(e, &src, &updated_manga) {
            Ok(c) => c,
            Err(msg) => return Err(fail(e, "java", msg)),
        }
    } else {
        existing_chapters
    };
    Ok(json!({
        "manga": manga_json(&updated_manga),
        "chapters": updated_chapters.iter().map(chapter_json).collect::<Vec<_>>(),
    }))
}

fn op_pages(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let chapter = chapter_from(req.get("chapter").unwrap_or(&Value::Null));
    let src = source_by_id(e, id)?;
    match do_pages(e, &src, &chapter) {
        Ok(p) => Ok(Value::Array(p.iter().map(page_json).collect())),
        Err(msg) => Err(fail(e, "java", msg)),
    }
}

fn op_headers(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let src = source_by_id(e, id)?;
    match e.k.source_headers(&src) {
        Ok(hdrs) => Ok(json!({
            "headers": hdrs.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        })),
        Err(er) => Err(java_err(&mut e.k, er)),
    }
}

fn op_image_url(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let page = page_from(req.get("page").unwrap_or(&Value::Null));
    let src = source_by_id(e, id)?;
    let url = resolve_image_url(&mut e.k, &src, &page);
    Ok(json!({"imageUrl": url}))
}

fn op_image_request(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let page = page_from(req.get("page").unwrap_or(&Value::Null));
    let src = source_by_id(e, id)?;
    let url = resolve_image_url(&mut e.k, &src, &page);
    if url.is_empty() {
        return Err(err("bad_args", "page has no image url"));
    }
    DEFAULT_REFERER.with(|c| *c.borrow_mut() = base_url_of(&mut e.k, &src));
    CAPTURE.with(|c| *c.borrow_mut() = Some(Captured::default()));
    e.k.ctx().vm().http_cache.read_only = true;
    // The chain stops at the first network touch: our capture hook records the
    // request as it leaves the interceptors and answers with an empty 200, so
    // decrypt/auth interceptors may throw here — the captured request is what
    // we are after.
    let _ = image_response(&mut e.k, &src, &page, &url);
    let captured_empty = CAPTURE.with(|c| c.borrow().as_ref().map_or(true, |cap| cap.url.is_empty()));
    if captured_empty {
        let _ = e.k.image_data(&src, &url);
    }
    let cap = CAPTURE.with(|c| c.borrow_mut().take());
    e.k.ctx().vm().http_cache.read_only = false;
    match cap {
        Some(c) if !c.url.is_empty() => Ok(json!({
            "url": c.url,
            "method": c.method,
            "headers": c.headers.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        })),
        _ => Ok(json!({
            "url": url,
            "method": "GET",
            "headers": [],
            "note": "no interceptor reached the host layer; returned the plain image request",
        })),
    }
}

fn op_fetch_image(e: &mut Engine, req: &Value) -> R<Value> {
    use base64::Engine as _;
    let id = id_arg(req);
    let page = page_from(req.get("page").unwrap_or(&Value::Null));
    let src = source_by_id(e, id)?;
    let url = resolve_image_url(&mut e.k, &src, &page);
    if url.is_empty() {
        return Err(err("bad_args", "page has no image url"));
    }
    LAST_CONTENT_TYPE.with(|c| *c.borrow_mut() = None);
    DEFAULT_REFERER.with(|c| *c.borrow_mut() = base_url_of(&mut e.k, &src));
    take_http_error();
    let (bytes, resp_mime) = match image_response(&mut e.k, &src, &page, &url) {
        Ok(resp) => match response_bytes(&mut e.k, resp) {
            Ok(b) => (b, response_content_type(&mut e.k, resp)),
            Err(msg) => return Err(fail(e, "java", msg)),
        },
        Err(JvmError::Resolution(_)) => match e.k.image_data(&src, &url) {
            Ok(b) => (b, None),
            Err(er) => return Err(java_err(&mut e.k, er)),
        },
        Err(er) => return Err(java_err(&mut e.k, er)),
    };
    let last_mime = LAST_CONTENT_TYPE.with(|c| c.borrow_mut().take());
    let mime = resp_mime.or(last_mime);
    Ok(json!({
        "url": url,
        "bytes": bytes.len(),
        "mime": mime,
        "base64": base64::engine::general_purpose::STANDARD.encode(&bytes),
    }))
}

fn op_preferences(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let src = source_by_id(e, id)?;
    if !e.k.has_preference_screen(&src) {
        return Ok(Value::Array(Vec::new()));
    }
    match e.k.preference_screen(&src) {
        Ok((screen_id, defs)) => {
            e.pref_screens.insert(id, screen_id);
            let mut out = Vec::new();
            for d in &defs {
                out.push(setting_json(&mut e.k, d));
            }
            Ok(Value::Array(out))
        }
        Err(er) => Err(java_err(&mut e.k, er)),
    }
}

fn op_click_preference(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let key = req
        .get("key")
        .and_then(|v| v.as_str())
        .ok_or_else(|| err("bad_args", "missing \"key\""))?
        .to_string();
    let src = source_by_id(e, id)?;
    let screen_id = match e.pref_screens.get(&id).copied() {
        Some(sid) => sid,
        None => {
            let (sid, _) = e
                .k
                .preference_screen(&src)
                .map_err(|er| java_err(&mut e.k, er))?;
            e.pref_screens.insert(id, sid);
            sid
        }
    };
    match e.k.click_preference(screen_id, &key) {
        Ok(outcome) => {
            let mut out = json!({ "toasts": outcome.toasts });
            if let Some(dlg) = &outcome.dialog {
                out["dialog"] = dialog_json(dlg);
            }
            Ok(out)
        }
        Err(er) => Err(java_err(&mut e.k, er)),
    }
}

fn op_dialog_action(e: &mut Engine, req: &Value) -> R<Value> {
    let dialog_id = match req.get("dialogId") {
        Some(Value::String(s)) => s.parse::<u32>().ok(),
        Some(v) => v.as_u64().map(|n| n as u32),
        None => None,
    }
    .ok_or_else(|| err("bad_args", "missing or invalid \"dialogId\""))?;
    let which = req
        .get("which")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| err("bad_args", "missing \"which\""))? as i32;
    let mut fields = Vec::new();
    if let Some(obj) = req.get("fields").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Ok(fid) = k.parse::<u32>() {
                let text = v.as_str().unwrap_or_default().to_string();
                fields.push((fid, text));
            }
        }
    }
    match e.k.dialog_action(dialog_id, which, &fields) {
        Ok(outcome) => {
            let mut out = json!({
                "dismissed": outcome.dismissed,
                "toasts": outcome.toasts,
            });
            if let Some(dlg) = &outcome.dialog {
                out["dialog"] = dialog_json(dlg);
            }
            Ok(out)
        }
        Err(er) => Err(java_err(&mut e.k, er)),
    }
}

fn op_set_preference(e: &mut Engine, req: &Value) -> R<Value> {
    let id = id_arg(req);
    let key = req
        .get("key")
        .and_then(|v| v.as_str())
        .ok_or_else(|| err("bad_args", "missing \"key\""))?
        .to_string();
    let value = preference_value(req.get("value").unwrap_or(&Value::Null));
    let src = source_by_id(e, id)?;
    let file = match e.k.preference_file(&src) {
        Ok(f) => f,
        Err(er) => return Err(java_err(&mut e.k, er)),
    };
    match e.k.update_setting(&file, &key, value) {
        Ok(()) => Ok(json!({"file": file, "key": key})),
        Err(er) => Err(err("io", format!("cannot persist setting: {er}"))),
    }
}

fn op_export_prefs(e: &mut Engine) -> R<Value> {
    let names = e.k.preference_file_names();
    let mut out = serde_json::Map::new();
    for name in names {
        let values = e.k.get_settings(&name);
        let mut obj = serde_json::Map::new();
        for (key, value) in values {
            obj.insert(key, preference_json(&value));
        }
        out.insert(name, Value::Object(obj));
    }
    Ok(Value::Object(out))
}

fn op_run_pending(e: &mut Engine, req: &Value) -> R<Value> {
    let max_jobs = req
        .get("maxJobs")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize);
    let (ran, remaining, next_due_ms) = e.k.run_pending(max_jobs);
    let mut out = json!({
        "ran": ran,
        "remaining": remaining,
    });
    if let Some(ms) = next_due_ms {
        out["nextDueMs"] = json!(ms);
    }
    Ok(out)
}

fn op_close(h: u32) -> R<Value> {
    ENGINES.with(|e| {
        let mut v = e.borrow_mut();
        match v.get_mut(h as usize) {
            Some(slot @ Some(_)) => {
                *slot = None;
                Ok(json!(null))
            }
            _ => Err(err("not_found", format!("no engine for handle {h}"))),
        }
    })
}
