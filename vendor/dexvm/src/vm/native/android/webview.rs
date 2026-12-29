//! wasm: `android.webkit.WebView` on top of the host's real browser page.
//!
//! State lives in `Native::List` payloads indexed by the constants below, so
//! the collector sees every reference. The host page is created by the first
//! load, because settings are written after the constructor.

use serde_json::{json, Value};

use super::*;
use crate::vm::main_loop::{host_call, on_thread, HostView};

const VIEW_CLIENT: usize = 0;
const VIEW_SETTINGS: usize = 1;
const VIEW_DESTROYED: usize = 2;

const SET_USER_AGENT: usize = 0;
const SET_JAVASCRIPT: usize = 1;
const SET_DOM_STORAGE: usize = 2;
const SET_BLOCK_IMAGE: usize = 3;
const SET_LOAD_IMAGES: usize = 4;
const SET_BLOCK_LOADS: usize = 5;
const SET_MIXED_CONTENT: usize = 6;
const SET_OVERVIEW: usize = 7;
const SET_WIDE_VIEWPORT: usize = 8;
const SET_DATABASE: usize = 9;

const REQUEST_URL: usize = 0;
const REQUEST_METHOD: usize = 1;
const REQUEST_HEADERS: usize = 2;
const REQUEST_MAIN_FRAME: usize = 3;

const RESPONSE_MIME: usize = 0;
const RESPONSE_ENCODING: usize = 1;
const RESPONSE_STATUS: usize = 2;
const RESPONSE_REASON: usize = 3;
const RESPONSE_HEADERS: usize = 4;
const RESPONSE_DATA: usize = 5;

const ERROR_CODE: usize = 0;
const ERROR_DESCRIPTION: usize = 1;

const GONE_DID_CRASH: usize = 0;

const INTERCEPT: (&str, &str) = (
    "shouldInterceptRequest",
    "(Landroid/webkit/WebView;Landroid/webkit/WebResourceRequest;)Landroid/webkit/WebResourceResponse;",
);

fn slot(vm: &mut Vm, obj: JValue, index: usize) -> R {
    match payload(vm, obj) {
        Some(Native::List(slots)) if index < slots.len() => Ok(slots[index]),
        _ => Err(npe(vm)),
    }
}

fn set_slot(vm: &mut Vm, obj: JValue, index: usize, value: JValue) -> R {
    match payload_mut(vm, obj) {
        Some(Native::List(slots)) if index < slots.len() => {
            slots[index] = value;
            Ok(JValue::Null)
        }
        _ => Err(npe(vm)),
    }
}

fn flag(vm: &mut Vm, obj: JValue, index: usize) -> Result<bool, NatErr> {
    let value = slot(vm, obj, index)?;
    Ok(bool_of(vm, value))
}

fn get<const I: usize>(vm: &mut Vm, args: &[JValue]) -> R {
    slot(vm, args[0], I)
}

fn set<const I: usize>(vm: &mut Vm, args: &[JValue]) -> R {
    set_slot(vm, args[0], I, args[1])
}

fn install(vm: &mut Vm, obj: JValue, slots: Vec<JValue>) -> R {
    let JValue::Obj(id) = obj else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::List(slots));
    Ok(JValue::Null)
}

fn opt_str(vm: &Vm, v: JValue) -> Option<String> {
    vm.str_of_jvalue(v)
}

fn str_or_null(vm: &mut Vm, v: &Value) -> JValue {
    match v.as_str() {
        Some(s) => new_str(vm, s),
        None => JValue::Null,
    }
}

// --- Looper / Handler ------------------------------------------------------

fn looper(vm: &mut Vm, main: bool) -> R {
    let known = if main {
        vm.main_loop.main_looper
    } else {
        vm.main_loop.worker_looper
    };
    if let Some(looper) = known {
        return Ok(looper);
    }
    let looper = alloc(vm, "Landroid/os/Looper;", Native::Opaque)?;
    if main {
        vm.main_loop.main_looper = Some(looper);
    } else {
        vm.main_loop.worker_looper = Some(looper);
    }
    Ok(looper)
}

fn looper_main(vm: &mut Vm, _args: &[JValue]) -> R {
    looper(vm, true)
}

fn looper_mine(vm: &mut Vm, _args: &[JValue]) -> R {
    let on_main = vm.main_loop.on_main;
    looper(vm, on_main)
}

fn handler_post_delayed(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    let delay = long_of(vm, args[2]);
    vm.main_loop.post_delayed(args[0], args[1], delay);
    Ok(JValue::Int(1))
}

fn handler_remove_callbacks(vm: &mut Vm, args: &[JValue]) -> R {
    let (handler, runnable) = (args[0], args[1]);
    vm.main_loop
        .tasks
        .retain(|t| t.handler != handler || t.runnable != runnable);
    Ok(JValue::Null)
}

// --- WebView ---------------------------------------------------------------

fn webview_init(vm: &mut Vm, args: &[JValue]) -> R {
    if vm.webview.is_none() {
        return Err(uoe(vm, "WebView is not provided by this host"));
    }
    let mut settings = vec![JValue::Int(0); SET_DATABASE + 1];
    settings[SET_USER_AGENT] = JValue::Null;
    settings[SET_LOAD_IMAGES] = JValue::Int(1);
    let settings = alloc(vm, "Landroid/webkit/WebSettings;", Native::List(settings))?;
    install(vm, args[0], vec![JValue::Null, settings, JValue::Int(0)])
}

fn host_id(vm: &Vm, view: JValue) -> Option<Value> {
    let JValue::Obj(obj) = view else { return None };
    let found = vm.main_loop.views.iter().find(|v| v.view == obj)?;
    Some(found.id.clone())
}

/// Whether the client's own class handles `shouldInterceptRequest`.
fn intercepts(vm: &mut Vm, client: JValue) -> bool {
    let key = (vm.intern(INTERCEPT.0), vm.intern(INTERCEPT.1));
    let mut class = vm.object_class(client);
    while let Some(id) = class {
        let c = &vm.classes[id as usize];
        if let Some(&slot) = c.dispatch.get(&key) {
            return !c.methods[slot as usize].is_native();
        }
        class = c.superclass;
    }
    false
}

fn load(vm: &mut Vm, view: JValue, mut request: Value) -> R {
    if flag(vm, view, VIEW_DESTROYED)? {
        return Ok(JValue::Null);
    }
    let id = match host_id(vm, view) {
        Some(id) => id,
        None => {
            let settings = slot(vm, view, VIEW_SETTINGS)?;
            let user_agent = slot(vm, settings, SET_USER_AGENT)?;
            let user_agent = opt_str(vm, user_agent).or_else(|| host_user_agent(vm));
            let block_images = flag(vm, settings, SET_BLOCK_IMAGE)?
                || !flag(vm, settings, SET_LOAD_IMAGES)?;
            let client = slot(vm, view, VIEW_CLIENT)?;
            let intercept = !client.is_null_ref() && intercepts(vm, client);
            let reply = host_call(
                vm,
                json!({
                    "op": "create",
                    "userAgent": user_agent,
                    "blockImages": block_images,
                    "intercept": intercept,
                }),
            )?;
            let id = reply.get("id").cloned().unwrap_or(Value::Null);
            if id.is_null() {
                return Err(ioe(vm, "WebView create failed: the host returned no id"));
            }
            vm.main_loop.views.push(HostView {
                view: view.as_obj(),
                id: id.clone(),
                gone: false,
            });
            id
        }
    };
    request["op"] = json!("load");
    request["id"] = id;
    host_call(vm, request)?;
    Ok(JValue::Null)
}

fn header_pairs(vm: &mut Vm, map: JValue) -> Result<Vec<[String; 2]>, NatErr> {
    let entries = match payload(vm, map) {
        Some(Native::Map(entries)) => entries.clone(),
        _ => return Ok(Vec::new()),
    };
    let mut pairs = Vec::with_capacity(entries.len());
    for (name, value) in entries {
        pairs.push([to_string_of(vm, name)?, to_string_of(vm, value)?]);
    }
    Ok(pairs)
}

fn webview_load_url(vm: &mut Vm, args: &[JValue]) -> R {
    let url = jstr(vm, args[1])?;
    if let Some(script) = url.strip_prefix("javascript:") {
        return evaluate(vm, args[0], &percent_decode(script), JValue::Null);
    }
    let headers = match args.get(2) {
        Some(&map) => header_pairs(vm, map)?,
        None => Vec::new(),
    };
    load(vm, args[0], json!({"url": url, "headers": headers}))
}

fn webview_load_data_with_base_url(vm: &mut Vm, args: &[JValue]) -> R {
    let base_url = opt_str(vm, args[1]).unwrap_or_else(|| "about:blank".to_string());
    let html = opt_str(vm, args[2]).unwrap_or_default();
    load(vm, args[0], json!({"baseUrl": base_url, "html": html}))
}

fn evaluate(vm: &mut Vm, view: JValue, script: &str, callback: JValue) -> R {
    if flag(vm, view, VIEW_DESTROYED)? {
        return Ok(JValue::Null);
    }
    let call_id = vm.main_loop.next_call_id();
    if !callback.is_null_ref() {
        vm.main_loop
            .callbacks
            .insert(call_id, (view.as_obj(), callback));
    }
    match host_id(vm, view) {
        Some(id) => {
            host_call(
                vm,
                json!({"op": "eval", "id": id, "callId": call_id, "script": script}),
            )?;
        }
        // Nothing is loaded yet, so there is no page to run it in.
        None => vm.main_loop.events.push_back((
            view.as_obj(),
            json!({"type": "evalResult", "callId": call_id, "json": "null"}),
        )),
    }
    Ok(JValue::Null)
}

fn webview_evaluate_javascript(vm: &mut Vm, args: &[JValue]) -> R {
    let script = jstr(vm, args[1])?;
    evaluate(vm, args[0], &script, args[2])
}

fn webview_destroy(vm: &mut Vm, args: &[JValue]) -> R {
    set_slot(vm, args[0], VIEW_DESTROYED, JValue::Int(1))?;
    let obj = args[0].as_obj();
    vm.main_loop.events.retain(|(view, _)| *view != obj);
    vm.main_loop.callbacks.retain(|_, (view, _)| *view != obj);
    if let Some(i) = vm.main_loop.views.iter().position(|v| v.view == obj) {
        let id = vm.main_loop.views.remove(i).id;
        // `destroy` never throws on Android, and it runs in `finally` blocks.
        if host_call(vm, json!({"op": "destroy", "id": id})).is_err() {
            log::warn!("WebView.destroy: the host reported a failure");
        }
    }
    Ok(JValue::Null)
}

fn webview_add_js_interface(_vm: &mut Vm, _args: &[JValue]) -> R {
    log::warn!("WebView.addJavascriptInterface is not supported; the page cannot call back");
    Ok(JValue::Null)
}

fn webview_class_loader(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Ljava/lang/ClassLoader;", Native::Opaque)
}

fn host_user_agent(vm: &Vm) -> Option<String> {
    #[cfg(feature = "tachiyomi")]
    return vm.default_user_agent.clone();
    #[cfg(not(feature = "tachiyomi"))]
    return None;
}

fn settings_user_agent(vm: &mut Vm, args: &[JValue]) -> R {
    let written = slot(vm, args[0], SET_USER_AGENT)?;
    if !written.is_null_ref() {
        return Ok(written);
    }
    let agent = host_user_agent(vm).unwrap_or_else(|| DEFAULT_USER_AGENT.to_string());
    Ok(new_str(vm, &agent))
}

// --- WebResourceResponse ---------------------------------------------------

fn response_init(vm: &mut Vm, args: &[JValue]) -> R {
    // Like Android, the short constructor leaves the status at 0.
    let slots = vec![
        args[1],
        args[2],
        JValue::Int(0),
        JValue::Null,
        JValue::Null,
        args[3],
    ];
    install(vm, args[0], slots)
}

fn response_init_full(vm: &mut Vm, args: &[JValue]) -> R {
    install(vm, args[0], args[1..=6].to_vec())
}

/// `reply.response` for what `shouldInterceptRequest` returned. A null
/// `bodyBase64` is a response without data, which Android treats as a failed
/// load rather than an empty one.
fn response_json(vm: &mut Vm, response: JValue) -> Result<Value, NatErr> {
    if response.is_null_ref() {
        return Ok(Value::Null);
    }
    let data = slot(vm, response, RESPONSE_DATA)?;
    let body = if data.is_null_ref() {
        None
    } else {
        match payload(vm, data) {
            Some(Native::ByteArrayInputStream { bytes, pos }) => {
                Some(STANDARD.encode(&bytes[(*pos).min(bytes.len())..]))
            }
            Some(Native::Reader(text)) => Some(STANDARD.encode(text.as_bytes())),
            _ => return Err(ioe(vm, "WebResourceResponse: unsupported stream")),
        }
    };
    let status = match slot(vm, response, RESPONSE_STATUS)? {
        JValue::Int(0) => 200,
        status => int_of(vm, status),
    };
    let mime = slot(vm, response, RESPONSE_MIME)?;
    let encoding = slot(vm, response, RESPONSE_ENCODING)?;
    let headers = slot(vm, response, RESPONSE_HEADERS)?;
    Ok(json!({
        "status": status,
        "headers": header_pairs(vm, headers)?,
        "mimeType": opt_str(vm, mime),
        "encoding": opt_str(vm, encoding),
        "bodyBase64": body,
    }))
}

// --- events ----------------------------------------------------------------

fn request_object(vm: &mut Vm, event: &Value) -> R {
    let url = event["url"].as_str().unwrap_or_default().to_string();
    let url = alloc(vm, "Landroid/net/Uri;", Native::URI(url))?;
    let method = new_str(vm, event["method"].as_str().unwrap_or("GET"));
    let mut headers = Vec::new();
    match &event["headers"] {
        Value::Array(pairs) => {
            for pair in pairs {
                if let (Some(name), Some(value)) = (pair[0].as_str(), pair[1].as_str()) {
                    headers.push((new_str(vm, name), new_str(vm, value)));
                }
            }
        }
        Value::Object(map) => {
            for (name, value) in map {
                if let Some(value) = value.as_str() {
                    headers.push((new_str(vm, name), new_str(vm, value)));
                }
            }
        }
        _ => {}
    }
    let headers = alloc(vm, "Ljava/util/HashMap;", Native::Map(headers))?;
    let main_frame = event["isForMainFrame"].as_bool().unwrap_or(false);
    let slots = vec![url, method, headers, JValue::Int(i32::from(main_frame))];
    alloc(
        vm,
        "Landroid/webkit/WebResourceRequest;",
        Native::List(slots),
    )
}

pub(crate) fn dispatch_event(vm: &mut Vm, view_id: u32, event: &Value) -> Result<(), NatErr> {
    let view = JValue::Obj(view_id);
    let kind = event["type"].as_str().unwrap_or_default();
    if kind == "evalResult" {
        let callback = event["callId"]
            .as_i64()
            .and_then(|id| vm.main_loop.callbacks.remove(&id));
        if let Some((_, callback)) = callback {
            let json = match &event["json"] {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            let json = new_str(vm, &json);
            on_thread(vm, true, |vm| {
                inv_virt(
                    vm,
                    callback,
                    "onReceiveValue",
                    "(Ljava/lang/Object;)V",
                    &[json],
                )
            })?;
        }
        return Ok(());
    }

    let client = slot(vm, view, VIEW_CLIENT)?;
    if kind == "request" {
        let mut response = Value::Null;
        if !client.is_null_ref() {
            let request = request_object(vm, event)?;
            // Android calls this one off the main thread.
            let result = on_thread(vm, false, |vm| {
                inv_virt(vm, client, INTERCEPT.0, INTERCEPT.1, &[view, request])
            })?;
            response = response_json(vm, result)?;
        }
        if let Some(id) = host_id(vm, view) {
            let request_id = event["requestId"].clone();
            host_call(
                vm,
                json!({"op": "reply", "id": id, "requestId": request_id, "response": response}),
            )?;
        }
        return Ok(());
    }

    if kind == "gone" {
        for host_view in &mut vm.main_loop.views {
            host_view.gone |= host_view.view == view_id;
        }
    }
    if client.is_null_ref() {
        return Ok(());
    }
    let (name, sig, args) = match kind {
        "pageStarted" => (
            "onPageStarted",
            "(Landroid/webkit/WebView;Ljava/lang/String;Landroid/graphics/Bitmap;)V",
            vec![view, str_or_null(vm, &event["url"]), JValue::Null],
        ),
        "pageFinished" => (
            "onPageFinished",
            "(Landroid/webkit/WebView;Ljava/lang/String;)V",
            vec![view, str_or_null(vm, &event["url"])],
        ),
        "error" => {
            let request = request_object(vm, event)?;
            let code = event["code"].as_i64().unwrap_or(-1) as i32;
            let message = new_str(vm, event["message"].as_str().unwrap_or_default());
            let error = alloc(
                vm,
                "Landroid/webkit/WebResourceError;",
                Native::List(vec![JValue::Int(code), message]),
            )?;
            (
                "onReceivedError",
                "(Landroid/webkit/WebView;Landroid/webkit/WebResourceRequest;Landroid/webkit/WebResourceError;)V",
                vec![view, request, error],
            )
        }
        "gone" => {
            let crashed = event["didCrash"].as_bool().unwrap_or(false);
            let detail = alloc(
                vm,
                "Landroid/webkit/RenderProcessGoneDetail;",
                Native::List(vec![JValue::Int(i32::from(crashed))]),
            )?;
            (
                "onRenderProcessGone",
                "(Landroid/webkit/WebView;Landroid/webkit/RenderProcessGoneDetail;)Z",
                vec![view, detail],
            )
        }
        other => {
            log::warn!("WebView: ignoring unknown host event {other:?}");
            return Ok(());
        }
    };
    on_thread(vm, true, |vm| inv_virt(vm, client, name, sig, &args))?;
    Ok(())
}

pub(crate) const WEBVIEW_TABLE: &[NativeEntry] = &[
    ne!("Landroid/os/Looper;", "getMainLooper", "()Landroid/os/Looper;", false, looper_main),
    ne!("Landroid/os/Looper;", "myLooper", "()Landroid/os/Looper;", false, looper_mine),
    ne!("Landroid/os/Handler;", "<init>", "(Landroid/os/Looper;)V", true, ui_noop),
    ne!("Landroid/os/Handler;", "post", "(Ljava/lang/Runnable;)Z", true, runnable_post),
    ne!("Landroid/os/Handler;", "postDelayed", "(Ljava/lang/Runnable;J)Z", true, handler_post_delayed),
    ne!("Landroid/os/Handler;", "removeCallbacks", "(Ljava/lang/Runnable;)V", true, handler_remove_callbacks),
    ne!("Landroid/webkit/WebView;", "<init>", "(Landroid/content/Context;)V", true, webview_init),
    ne!("Landroid/webkit/WebView;", "getSettings", "()Landroid/webkit/WebSettings;", true, get::<VIEW_SETTINGS>),
    ne!("Landroid/webkit/WebView;", "setWebViewClient", "(Landroid/webkit/WebViewClient;)V", true, set::<VIEW_CLIENT>),
    ne!("Landroid/webkit/WebView;", "setWebChromeClient", "(Landroid/webkit/WebChromeClient;)V", true, ui_noop),
    ne!("Landroid/webkit/WebView;", "loadUrl", "(Ljava/lang/String;)V", true, webview_load_url),
    ne!("Landroid/webkit/WebView;", "loadUrl", "(Ljava/lang/String;Ljava/util/Map;)V", true, webview_load_url),
    ne!("Landroid/webkit/WebView;", "loadDataWithBaseURL", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V", true, webview_load_data_with_base_url),
    ne!("Landroid/webkit/WebView;", "evaluateJavascript", "(Ljava/lang/String;Landroid/webkit/ValueCallback;)V", true, webview_evaluate_javascript),
    ne!("Landroid/webkit/WebView;", "stopLoading", "()V", true, ui_noop),
    ne!("Landroid/webkit/WebView;", "destroy", "()V", true, webview_destroy),
    ne!("Landroid/webkit/WebView;", "addJavascriptInterface", "(Ljava/lang/Object;Ljava/lang/String;)V", true, webview_add_js_interface),
    ne!("Landroid/webkit/WebView;", "removeJavascriptInterface", "(Ljava/lang/String;)V", true, ui_noop),
    ne!("Landroid/webkit/WebView;", "setLayoutParams", "(Landroid/view/ViewGroup$LayoutParams;)V", true, ui_noop),
    ne!("Landroid/webkit/WebView;", "setLayerType", "(ILandroid/graphics/Paint;)V", true, ui_noop),
    ne!("Landroid/webkit/WebView;", "onResume", "()V", true, ui_noop),
    ne!("Landroid/webkit/WebView;", "resumeTimers", "()V", true, ui_noop),
    ne!("Landroid/webkit/WebView;", "getWebViewClassLoader", "()Ljava/lang/ClassLoader;", false, webview_class_loader),
    // Null is what Android reports when no WebView is installed.
    ne!("Landroid/webkit/WebView;", "getCurrentWebViewPackage", "()Landroid/content/pm/PackageInfo;", false, ui_null),
    ne!("Landroid/webkit/WebViewClient;", "<init>", "()V", true, ui_noop),
    ne!("Landroid/webkit/WebViewClient;", "shouldInterceptRequest", "(Landroid/webkit/WebView;Landroid/webkit/WebResourceRequest;)Landroid/webkit/WebResourceResponse;", true, ui_null),
    ne!("Landroid/webkit/WebViewClient;", "onPageStarted", "(Landroid/webkit/WebView;Ljava/lang/String;Landroid/graphics/Bitmap;)V", true, ui_noop),
    ne!("Landroid/webkit/WebViewClient;", "onPageFinished", "(Landroid/webkit/WebView;Ljava/lang/String;)V", true, ui_noop),
    ne!("Landroid/webkit/WebViewClient;", "onReceivedError", "(Landroid/webkit/WebView;Landroid/webkit/WebResourceRequest;Landroid/webkit/WebResourceError;)V", true, ui_noop),
    ne!("Landroid/webkit/WebViewClient;", "onRenderProcessGone", "(Landroid/webkit/WebView;Landroid/webkit/RenderProcessGoneDetail;)Z", true, ui_false),
    ne!("Landroid/webkit/WebSettings;", "getUserAgentString", "()Ljava/lang/String;", true, settings_user_agent),
    ne!("Landroid/webkit/WebSettings;", "setUserAgentString", "(Ljava/lang/String;)V", true, set::<SET_USER_AGENT>),
    ne!("Landroid/webkit/WebSettings;", "getJavaScriptEnabled", "()Z", true, get::<SET_JAVASCRIPT>),
    ne!("Landroid/webkit/WebSettings;", "setJavaScriptEnabled", "(Z)V", true, set::<SET_JAVASCRIPT>),
    ne!("Landroid/webkit/WebSettings;", "getDomStorageEnabled", "()Z", true, get::<SET_DOM_STORAGE>),
    ne!("Landroid/webkit/WebSettings;", "setDomStorageEnabled", "(Z)V", true, set::<SET_DOM_STORAGE>),
    ne!("Landroid/webkit/WebSettings;", "getBlockNetworkImage", "()Z", true, get::<SET_BLOCK_IMAGE>),
    ne!("Landroid/webkit/WebSettings;", "setBlockNetworkImage", "(Z)V", true, set::<SET_BLOCK_IMAGE>),
    ne!("Landroid/webkit/WebSettings;", "setLoadsImagesAutomatically", "(Z)V", true, set::<SET_LOAD_IMAGES>),
    ne!("Landroid/webkit/WebSettings;", "setBlockNetworkLoads", "(Z)V", true, set::<SET_BLOCK_LOADS>),
    ne!("Landroid/webkit/WebSettings;", "getMixedContentMode", "()I", true, get::<SET_MIXED_CONTENT>),
    ne!("Landroid/webkit/WebSettings;", "setMixedContentMode", "(I)V", true, set::<SET_MIXED_CONTENT>),
    ne!("Landroid/webkit/WebSettings;", "getLoadWithOverviewMode", "()Z", true, get::<SET_OVERVIEW>),
    ne!("Landroid/webkit/WebSettings;", "setLoadWithOverviewMode", "(Z)V", true, set::<SET_OVERVIEW>),
    ne!("Landroid/webkit/WebSettings;", "getUseWideViewPort", "()Z", true, get::<SET_WIDE_VIEWPORT>),
    ne!("Landroid/webkit/WebSettings;", "setUseWideViewPort", "(Z)V", true, set::<SET_WIDE_VIEWPORT>),
    ne!("Landroid/webkit/WebSettings;", "setDatabaseEnabled", "(Z)V", true, set::<SET_DATABASE>),
    ne!("Landroid/webkit/WebSettings;", "getDefaultUserAgent", "(Landroid/content/Context;)Ljava/lang/String;", false, default_user_agent),
    ne!("Landroid/webkit/WebResourceRequest;", "getUrl", "()Landroid/net/Uri;", true, get::<REQUEST_URL>),
    ne!("Landroid/webkit/WebResourceRequest;", "getMethod", "()Ljava/lang/String;", true, get::<REQUEST_METHOD>),
    ne!("Landroid/webkit/WebResourceRequest;", "getRequestHeaders", "()Ljava/util/Map;", true, get::<REQUEST_HEADERS>),
    ne!("Landroid/webkit/WebResourceRequest;", "isForMainFrame", "()Z", true, get::<REQUEST_MAIN_FRAME>),
    ne!("Landroid/webkit/WebResourceResponse;", "<init>", "(Ljava/lang/String;Ljava/lang/String;Ljava/io/InputStream;)V", true, response_init),
    ne!("Landroid/webkit/WebResourceResponse;", "<init>", "(Ljava/lang/String;Ljava/lang/String;ILjava/lang/String;Ljava/util/Map;Ljava/io/InputStream;)V", true, response_init_full),
    ne!("Landroid/webkit/WebResourceResponse;", "getMimeType", "()Ljava/lang/String;", true, get::<RESPONSE_MIME>),
    ne!("Landroid/webkit/WebResourceResponse;", "getEncoding", "()Ljava/lang/String;", true, get::<RESPONSE_ENCODING>),
    ne!("Landroid/webkit/WebResourceResponse;", "getStatusCode", "()I", true, get::<RESPONSE_STATUS>),
    ne!("Landroid/webkit/WebResourceResponse;", "getReasonPhrase", "()Ljava/lang/String;", true, get::<RESPONSE_REASON>),
    ne!("Landroid/webkit/WebResourceResponse;", "getResponseHeaders", "()Ljava/util/Map;", true, get::<RESPONSE_HEADERS>),
    ne!("Landroid/webkit/WebResourceResponse;", "getData", "()Ljava/io/InputStream;", true, get::<RESPONSE_DATA>),
    ne!("Landroid/webkit/WebResourceError;", "getErrorCode", "()I", true, get::<ERROR_CODE>),
    ne!("Landroid/webkit/WebResourceError;", "getDescription", "()Ljava/lang/CharSequence;", true, get::<ERROR_DESCRIPTION>),
    ne!("Landroid/webkit/RenderProcessGoneDetail;", "didCrash", "()Z", true, get::<GONE_DID_CRASH>),
];
