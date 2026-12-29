//! Heap objects: the object arena, native-backed objects, and arrays.

use crate::vm::value::JValue;

/// Deferred RxJava 1 operations. Keeping callbacks in the heap payload lets
/// `fromCallable` and its operator chain run when the stream is consumed.
#[derive(Debug, Clone)]
pub enum RxOperator {
    Map(JValue),
    FlatMap(JValue),
    DoOnNext(JValue),
    ToList,
    OnErrorReturn(JValue),
    OnErrorResumeNext(JValue),
    DoOnTerminate(JValue),
}

#[derive(Debug, Clone)]
pub enum ArrayData {
    Byte(Vec<i8>),
    Char(Vec<u16>),
    Short(Vec<i16>),
    Int(Vec<i32>),
    Long(Vec<i64>),
    Float(Vec<f32>),
    Double(Vec<f64>),
    Bool(Vec<bool>),
    Obj(Vec<JValue>),
}

impl ArrayData {
    /// Allocate a fresh zeroed array for the given element descriptor.
    pub fn new(elem_desc: &str, len: usize) -> ArrayData {
        match elem_desc {
            "B" => ArrayData::Byte(vec![0; len]),
            "C" => ArrayData::Char(vec![0; len]),
            "S" => ArrayData::Short(vec![0; len]),
            "I" => ArrayData::Int(vec![0; len]),
            "J" => ArrayData::Long(vec![0; len]),
            "F" => ArrayData::Float(vec![0.0; len]),
            "D" => ArrayData::Double(vec![0.0; len]),
            "Z" => ArrayData::Bool(vec![false; len]),
            _ => ArrayData::Obj(vec![JValue::Null; len]),
        }
    }

    pub fn elem_desc(&self) -> &'static str {
        match self {
            ArrayData::Byte(_) => "B",
            ArrayData::Char(_) => "C",
            ArrayData::Short(_) => "S",
            ArrayData::Int(_) => "I",
            ArrayData::Long(_) => "J",
            ArrayData::Float(_) => "F",
            ArrayData::Double(_) => "D",
            ArrayData::Bool(_) => "Z",
            ArrayData::Obj(_) => "Ljava/lang/Object;",
        }
    }

    pub fn len(&self) -> usize {
        match self {
            ArrayData::Byte(v) => v.len(),
            ArrayData::Char(v) => v.len(),
            ArrayData::Short(v) => v.len(),
            ArrayData::Int(v) => v.len(),
            ArrayData::Long(v) => v.len(),
            ArrayData::Float(v) => v.len(),
            ArrayData::Double(v) => v.len(),
            ArrayData::Bool(v) => v.len(),
            ArrayData::Obj(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, i: usize) -> JValue {
        match self {
            ArrayData::Byte(v) => JValue::Int(i32::from(v[i])),
            ArrayData::Char(v) => JValue::Int(i32::from(v[i])),
            ArrayData::Short(v) => JValue::Int(i32::from(v[i])),
            ArrayData::Int(v) => JValue::Int(v[i]),
            ArrayData::Long(v) => JValue::Long(v[i]),
            ArrayData::Float(v) => JValue::Float(v[i]),
            ArrayData::Double(v) => JValue::Double(v[i]),
            ArrayData::Bool(v) => JValue::Int(i32::from(v[i])),
            ArrayData::Obj(v) => v[i],
        }
    }

    pub fn set(&mut self, i: usize, v: JValue) {
        match self {
            ArrayData::Byte(d) => d[i] = v.as_int() as i8,
            ArrayData::Char(d) => d[i] = v.as_int() as u16,
            ArrayData::Short(d) => d[i] = v.as_int() as i16,
            ArrayData::Int(d) => d[i] = v.as_int(),
            ArrayData::Long(d) => d[i] = v.as_long(),
            ArrayData::Float(d) => {
                d[i] = match v {
                    JValue::Float(f) => f,
                    JValue::Int(i) => i as f32,
                    _ => panic!("float array store of {v:?}"),
                }
            }
            ArrayData::Double(d) => {
                d[i] = match v {
                    JValue::Double(f) => f,
                    JValue::Float(f) => f64::from(f),
                    JValue::Long(l) => l as f64,
                    JValue::Int(i) => f64::from(i),
                    _ => panic!("double array store of {v:?}"),
                }
            }
            ArrayData::Bool(d) => d[i] = v.truthy(),
            ArrayData::Obj(d) => d[i] = v,
        }
    }
}

/// Opaque handle to a parsed HTML document; Debug prints only the pointer.
#[cfg(feature = "jsoup")]
#[derive(Clone)]
pub struct JsoupDocRef {
    pub doc: std::rc::Rc<dom_query::Document>,
    /// The URI the document was parsed with (the response URL).
    pub location: String,
    /// What `abs:` attributes resolve against: the location or a `<base href>`.
    pub base: String,
}

#[cfg(feature = "jsoup")]
impl std::fmt::Debug for JsoupDocRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JsoupDoc({:p})", std::rc::Rc::as_ptr(&self.doc))
    }
}

#[cfg(feature = "jsoup")]
impl JsoupDocRef {
    pub fn new(doc: dom_query::Document) -> Self {
        JsoupDocRef {
            doc: std::rc::Rc::new(doc),
            location: String::new(),
            base: String::new(),
        }
    }
}

/// A parsed JSON value tree (kotlinx.serialization JsonElement model).
#[derive(Debug, Clone, PartialEq)]
pub enum JsonVal {
    Object(Vec<(String, JsonVal)>),
    Array(Vec<JsonVal>),
    Str(String),
    Int(i64),
    Double(f64),
    /// A number whose text the other two would not reproduce, such as `1.50`.
    Number(String),
    Bool(bool),
    Null,
}

impl JsonVal {
    /// `Int` or `Double` for a `Number`; anything else unchanged.
    pub(crate) fn plain_number(&self) -> std::borrow::Cow<'_, JsonVal> {
        use std::borrow::Cow;
        match self {
            JsonVal::Number(text) => match text.parse::<i64>() {
                Ok(i) => Cow::Owned(JsonVal::Int(i)),
                Err(_) => Cow::Owned(JsonVal::Double(text.parse().unwrap_or(f64::NAN))),
            },
            other => Cow::Borrowed(other),
        }
    }

    /// The value of a JSON number literal.
    pub(crate) fn number(text: &str) -> Option<JsonVal> {
        if let Ok(i) = text.parse::<i64>() {
            if i.to_string() == text {
                return Some(JsonVal::Int(i));
            }
        }
        let d = text.parse::<f64>().ok()?;
        if crate::vm::native::fmt_f64(d) == text {
            return Some(JsonVal::Double(d));
        }
        Some(JsonVal::Number(text.to_string()))
    }
}

/// kotlinx.serialization Json configuration captured from `Json { ... }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JsonConfig {
    pub ignore_unknown_keys: bool,
    pub encode_defaults: bool,
    pub explicit_nulls: bool,
    pub lenient: bool,
    pub allow_trailing_comma: bool,
    pub allow_special_floating_point_values: bool,
    pub pretty_print: bool,
    pub use_array_polymorphism: bool,
    pub coerce_input_values: bool,
}

impl Default for JsonConfig {
    fn default() -> Self {
        Self {
            ignore_unknown_keys: false,
            encode_defaults: false,
            explicit_nulls: true,
            lenient: false,
            allow_trailing_comma: false,
            allow_special_floating_point_values: false,
            pretty_print: false,
            use_array_polymorphism: false,
            coerce_input_values: false,
        }
    }
}

impl JsonConfig {
    /// The `Json` that Mihon hands out through Injekt.
    pub(crate) fn app() -> Self {
        Self {
            ignore_unknown_keys: true,
            explicit_nulls: false,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PreferenceValue {
    Bool(bool),
    String(String),
    Int(i32),
    Long(i64),
    Float(f32),
    // wasm: SharedPreferences string set (MultiSelectListPreference).
    StringSet(Vec<String>),
}

#[derive(Debug, Clone)]
pub enum PreferenceEdit {
    Put(String, PreferenceValue),
    Remove(String),
}

/// Primitive serializers used by compiler-generated kotlinx.serialization
/// bytecode.  The serializer implementations themselves are host-backed; the
/// generated model serializers remain ordinary DEX bytecode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimitiveSerializerKind {
    String,
    Int,
    Long,
    Float,
    Double,
    /// kotlin.time.Instant as ISO-8601 text.
    Instant,
}

/// protobuf wire-format value (kotlinx-serialization-protobuf shim).
#[derive(Debug, Clone)]
pub enum WireValue {
    Varint(i64),
    Fixed64(u64),
    Bytes(Vec<u8>),
    Fixed32(u32),
}

/// A lazy kotlin.sequences.Sequence operator applied to an upstream sequence.
#[derive(Debug, Clone)]
pub enum SeqOp {
    Map(JValue),
    MapIndexed(JValue),
    MapNotNull(JValue),
    Filter(JValue),
    FilterNot(JValue),
    FilterNotNull,
    Take(usize),
    Drop(usize),
    TakeWhile(JValue),
}

/// Source of a lazy sequence. Evaluated on demand by kotlin/sequences.rs.
#[derive(Debug, Clone)]
pub enum SeqSource {
    /// `generateSequence(seed, next)`: yields seed, then next(value) until null.
    Seed { seed: JValue, next: JValue },
    /// `generateSequence(next)`: calls the Function0 until it returns null.
    Generator { next: JValue },
    /// `sequence { }`: the suspending block, started anew by every iterator.
    Block { block: JValue },
    /// An operator over another sequence object.
    Upstream { upstream: JValue, op: SeqOp },
}

/// wasm: the OkHttpClient settings that change what a call does.
#[derive(Debug, Clone)]
pub struct HttpClientConfig {
    /// An `okhttp3.Cache`, or null.
    pub cache: JValue,
    /// Null for the app's own jar, which the host owns.
    pub cookie_jar: JValue,
    pub authenticator: JValue,
    pub follow_redirects: bool,
    pub follow_ssl_redirects: bool,
}

impl HttpClientConfig {
    pub fn new(cache: JValue) -> Self {
        HttpClientConfig {
            cache,
            cookie_jar: JValue::Null,
            authenticator: JValue::Null,
            follow_redirects: true,
            follow_ssl_redirects: true,
        }
    }

    fn refs(&self) -> [JValue; 3] {
        [self.cache, self.cookie_jar, self.authenticator]
    }
}

/// wasm: `Response.cacheResponse` and `Response.networkResponse`.
#[derive(Debug, Clone, Copy)]
pub struct ResponseLinks {
    pub cache: JValue,
    pub network: JValue,
}

impl Default for ResponseLinks {
    fn default() -> Self {
        ResponseLinks {
            cache: JValue::Null,
            network: JValue::Null,
        }
    }
}

/// wasm: okhttp3.Cookie.
#[derive(Debug, Clone)]
pub struct CookieData {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub host_only: bool,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    /// Epoch milliseconds; `None` for a session cookie.
    pub expires_at: Option<i64>,
}

impl Default for CookieData {
    fn default() -> Self {
        CookieData {
            name: String::new(),
            value: String::new(),
            domain: String::new(),
            host_only: false,
            path: "/".into(),
            secure: false,
            http_only: false,
            expires_at: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum ComparatorOp {
    Natural,
    Reverse,
    IgnoreCase,
    /// The second comparator breaks ties of the first.
    Then(JValue, JValue),
    Reversed(JValue),
}

/// Native (Rust-backed) objects. Objects of shim classes carry one of these
/// instead of interpreted fields.
#[derive(Clone)]
pub enum Native {
    /// java.lang.String payload.
    Str(String),
    /// Java array storage.
    Array(ArrayData),
    /// java.lang.Class instance: wraps a class id, or a primitive descriptor.
    ClassObj(ClassOrPrim),
    /// java.lang.Throwable and subclasses.
    Throwable {
        message: Option<String>,
        cause: JValue,
    },
    /// java.lang.StringBuilder.
    StringBuilder(String),
    // boxed primitives
    IntBox(i32),
    LongBox(i64),
    FloatBox(f32),
    DoubleBox(f64),
    CharBox(u16),
    BoolBox(bool),
    ShortBox(i16),
    ByteBox(i8),
    /// java.lang.Enum instances.
    Enum {
        name: String,
        ordinal: i32,
    },
    /// java.lang.reflect.Field (from Class.getDeclaredField).
    Field {
        class: u32,
        name: u32,
    },
    /// kotlin.io.encoding.Base64 configured instance.
    Base64(crate::vm::native::kotlin::kbase64::Base64Cfg),
    /// Kotlin `compareBy` / `thenBy` comparator.
    Comparator {
        selectors: Vec<JValue>,
        descending: bool,
    },
    /// kotlinx.serialization.SealedClassSerializer. `discriminator` is the
    /// base class's `@JsonClassDiscriminator`.
    SealedSerializer {
        name: String,
        classes: Vec<JValue>,
        serializers: Vec<JValue>,
        discriminator: Option<String>,
    },
    /// Comparators built from other comparators or a fixed order.
    ComparatorOp(ComparatorOp),
    /// java.util.concurrent.atomic.AtomicBoolean.
    AtomicBool(bool),
    /// java.util.concurrent.atomic.AtomicInteger.
    AtomicInt(i32),
    /// java.util.concurrent.CountDownLatch count.
    CountDownLatch(i32),
    /// kotlinx.coroutines Mutex state; coroutines execute synchronously here.
    Mutex {
        locked: bool,
    },
    /// kotlinx.coroutines Semaphore state (synchronous cooperative VM).
    KotlinxSemaphore {
        permits: i32,
        max: i32,
    },
    /// java.time.LocalDate (signed days since epoch).
    LocalDay(i64),
    /// java.time.Instant / ZonedDateTime (epoch millis).
    EpochMillis(i64),
    List(Vec<JValue>),
    /// java.util.HashMap / LinkedHashMap.
    Map(Vec<(JValue, JValue)>),
    /// java.util.HashSet / LinkedHashSet.
    Set(Vec<JValue>),
    /// Iterators.
    Iter(IterKind),
    #[cfg(feature = "kotlin")]
    SeqIter {
        iter: Box<crate::vm::native::kotlin::SeqIter>,
        peeked: Option<Option<JValue>>,
    },
    /// java.util.Map.Entry.
    MapEntry {
        map: u32,
        idx: usize,
        /// The entry when it was handed out: it outlives its place in the map.
        key: JValue,
        value: JValue,
    },
    /// java.util.regex.Pattern (source kept for `pattern()`/`toString()`).
    Pattern {
        re: fancy_regex::Regex,
        source: String,
    },
    /// java.util.regex.Matcher.
    Matcher(MatcherState),
    /// okhttp3.ResponseBody with a binary payload (image bytes etc.) and optional MediaType.
    RespBody {
        bytes: Vec<u8>,
        content_type: Option<String>,
    },
    /// okhttp3.RequestBody: serialized bytes plus the media type supplied by
    /// the extension (used for the `Content-Type` request header).
    RequestBody {
        data: Vec<u8>,
        content_type: Option<String>,
    },
    /// java.io.ByteArrayInputStream: cursor over in-memory bytes.
    ByteArrayInputStream {
        bytes: Vec<u8>,
        pos: usize,
    },
    /// java.io.InputStreamReader decoded text.
    Reader(String),
    /// java.io.ByteArrayOutputStream accumulated bytes.
    ByteArrayOutputStream(Vec<u8>),
    /// java.io.OutputStream view that appends to an okio Buffer.
    OkioOutputStream(u32),
    /// java.util.ResourceBundle key/value entries.
    ResourceBundle(Vec<(String, String)>),
    /// okio.BufferedSource / okio.Buffer sharing a byte cursor.
    OkioBuf {
        bytes: Vec<u8>,
        pos: usize,
    },
    /// okio Sink / BufferedSink backed by a permission-checked host file.
    OkioSink {
        path: String,
        bytes: Vec<u8>,
        flushed: usize,
        closed: bool,
    },
    /// okhttp3.OkHttpClient built from a builder: keeps interceptor lists.
    OkHttpClient {
        interceptors: Vec<JValue>,
        network_interceptors: Vec<JValue>,
        // wasm:
        config: HttpClientConfig,
    },
    /// okhttp3.Call: request plus the originating client (chain execution).
    Call {
        request: JValue,
        client: JValue,
        canceled: bool,
        // wasm: ignore the client's cache, as Mihon does for page images.
        cacheless: bool,
    },
    /// okhttp3.Interceptor$Chain under execution.
    Chain {
        /// Application interceptors, or the network ones when `network` is set.
        interceptors: Vec<JValue>,
        pos: usize,
        request: JValue,
        call: JValue,
        // wasm: past the last application interceptor come redirects, cookies
        // and the cache; past the last network interceptor comes the host.
        network: bool,
    },
    /// okhttp3.Response$Builder for interceptor rewrites.
    ResponseBuilder {
        code: i32,
        message: String,
        headers: Vec<(String, String)>,
        body: Option<JValue>,
        request: Option<JValue>,
        prior: Option<JValue>,
        // wasm:
        links: ResponseLinks,
    },
    /// java.security.MessageDigest: algorithm code + accumulated input.
    ///
    /// 0 = SHA-256, 1 = SHA-1, 2 = MD5, 3 = SHA-384, 4 = SHA-512.
    MessageDigest {
        algo: u8,
        buf: Vec<u8>,
    },
    /// java.security.SecureRandom: xorshift64* state.
    SecureRandom(u64),
    /// javax.crypto.Cipher: AES GCM/CBC/ECB state machine.
    ///
    /// `mode` mirrors the JCE constants: 1 = ENCRYPT, 2 = DECRYPT, 0 = unset.
    CipherState {
        transformation: String,
        mode: u8,
        key: Vec<u8>,
        iv: Vec<u8>,
        tag_bits: usize,
        aad: Vec<u8>,
        /// RSA public key (big-endian) when the transformation is RSA.
        rsa_modulus: Vec<u8>,
        rsa_exponent: Vec<u8>,
    },
    /// javax.crypto.spec.SecretKeySpec key bytes.
    Key(Vec<u8>),
    /// javax.crypto.spec.GCMParameterSpec: tag bits + IV.
    GcmSpec {
        tag_bits: i32,
        iv: Vec<u8>,
    },
    /// javax.crypto.spec.PBEKeySpec: password + salt + iteration/length params.
    PbeKeySpec {
        password: Vec<u8>,
        salt: Vec<u8>,
        iterations: i32,
        key_len_bits: i32,
    },
    /// javax.crypto.Mac: algorithm name + HMAC key + accumulated update bytes.
    Mac {
        algorithm: String,
        key: Vec<u8>,
        // wasm: accumulated bytes from Mac.update(...) before no-arg doFinal().
        buf: Vec<u8>,
    },
    /// java.util.zip.Inflater: accumulates `setInput` bytes, then
    /// decompresses in one shot on the first `inflate` call.
    Inflater {
        input: Vec<u8>,
        nowrap: bool,
        output: Option<Vec<u8>>,
        out_pos: usize,
    },
    /// java.util.concurrent.Semaphore: available permit count. This VM is
    /// single-threaded, so acquire/tryAcquire never actually block.
    Semaphore(i32),
    /// java.util.zip.ZipInputStream: eagerly-extracted (name, content)
    /// entries plus a cursor for `getNextEntry`.
    ZipReader {
        entries: Vec<(String, Vec<u8>)>,
        idx: i32,
    },
    /// java.util.zip.ZipEntry: just its name (index into the ZipReader that
    /// produced it isn't tracked — good enough for the metadata-only
    /// getName/getNextEntry usage seen in practice).
    ZipEntryName(String),
    /// java.math.BigInteger: arbitrary-precision signed integer.
    BigInt(num_bigint::BigInt),
    /// java.math.BigDecimal: unscaled value + scale (the standard Java
    /// representation).
    BigDecimal {
        unscaled: num_bigint::BigInt,
        scale: i32,
    },
    /// java.nio.ByteBuffer: backing bytes plus a read/write cursor.
    ByteBuffer {
        data: Vec<u8>,
        pos: usize,
        limit: usize,
        big_endian: bool,
    },
    /// java.io.PrintStream (writes to the VM output sink).
    PrintStream,
    /// java.util.Random (xorshift64*).
    Random(u64),
    /// java.util.Date (epoch millis).
    Date(i64),
    /// java.util.Calendar (UTC epoch millis; host timezone-independent).
    Calendar(i64),
    /// java.util.Locale and other inert Java objects.
    Opaque,
    /// java.lang.Thread. Execution is synchronous, but observable thread
    /// properties and interruption state follow the Java API.
    Thread {
        name: String,
        daemon: bool,
        alive: bool,
        interrupted: bool,
        started: bool,
        runnable: JValue,
    },
    /// Android SharedPreferences handle and a transactional editor.
    SharedPreferences(String),
    SharedPreferencesEditor {
        name: String,
        edits: Vec<PreferenceEdit>,
        clear: bool,
    },
    /// android.content.Intent: action/data and primitive/object extras.
    Intent {
        action: Option<String>,
        data: Option<String>,
        extras: Vec<(String, JValue)>,
    },
    /// android.app.Activity lifecycle state. UI launching remains host-owned.
    Activity {
        intent: JValue,
        finished: bool,
    },
    /// AndroidX Preference state used by headless settings screens.
    Preference {
        key: Option<JValue>,
        title: Option<JValue>,
        summary: Option<JValue>,
        default_value: JValue,
        enabled: bool,
        visible: bool,
        entries: Vec<JValue>,
        entry_values: Vec<JValue>,
        // wasm: OnPreferenceClickListener installed via setOnPreferenceClickListener.
        on_click: Option<JValue>,
    },
    PreferenceScreen {
        children: Vec<JValue>,
        title: Option<JValue>,
    },
    // wasm: Reflection constructor handle from Class.getConstructor / getDeclaredConstructor.
    Constructor {
        class: u32,
        sig: String,
    },
    // wasm: Headless Android UI primitives for clickable Preference AlertDialogs & Toasts.
    Toast(String),
    ViewGroup {
        children: Vec<JValue>,
    },
    EditText {
        text: String,
        hint: String,
        input_type: i32,
        on_click: Option<JValue>,
    },
    DialogButton {
        dialog: u32,
        which: i32,
        text: String,
        on_click: Option<JValue>,
    },
    AlertDialogBuilder {
        title: Option<String>,
        message: Option<String>,
        view: Option<JValue>,
        buttons: Vec<(i32, String, Option<JValue>)>,
    },
    AlertDialog {
        title: Option<String>,
        message: Option<String>,
        view: Option<JValue>,
        /// `(which, text, builder_listener, button_view_obj_id)`
        buttons: Vec<(i32, String, Option<JValue>, u32)>,
        on_show: Option<JValue>,
        shown: bool,
        dismissed: bool,
    },
    /// android.graphics.Bitmap: ARGB 32-bit pixel buffer.
    Bitmap {
        width: i32,
        height: i32,
        pixels: Vec<u32>,
    },
    /// android.graphics.Canvas: destination bitmap (arena id).
    Canvas {
        bitmap: u32,
        transform: [f32; 6],
        stack: Vec<[f32; 6]>,
    },
    /// android.graphics.Paint drawing state.
    Paint {
        color: i32,
        text_size: f32,
        stroke_width: f32,
        style: i32,
    },
    /// android.graphics.Rect (integer bounds).
    Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    },
    /// android.graphics.RectF (float bounds).
    RectF {
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
    },
    /// org.json.JSONObject: insertion-ordered key/value pairs.
    JsonObj(Vec<(String, JValue)>),
    /// org.json.JSONArray: indexed values.
    JsonArr(Vec<JValue>),
    /// app.cash.quickjs.QuickJs host engine (real QuickJS via rquickjs).
    #[cfg(feature = "quickjs")]
    QuickJs(std::rc::Rc<QuickJsHost>),
    /// java.io.File: real host path. Every `File` method operates on the
    /// actual filesystem (mkdirs/exists/lastModified/resolve/...).
    File {
        path: String,
    },
    /// java.lang.reflect.Type produced by `FullTypeReference.getType()`:
    /// carries the concrete descriptor from the receiver's generic signature.
    Type {
        desc: String,
    },
    /// java.util.TimeZone (zone id string, e.g. "UTC", "GMT+07:00").
    TimeZone(String),
    /// java.text.SimpleDateFormat: pattern + resolved time zone id.
    DateFormatter {
        pattern: String,
        zone: String,
    },
    /// java.text.ParsePosition (current index).
    ParsePosition(i32),
    /// java.util.ArrayDeque (a FIFO list for our purposes).
    ArrayDeque(Vec<JValue>),
    /// java.util.concurrent.locks.ReentrantLock.
    ReentrantLock {
        locked: bool,
    },
    /// okhttp3.OkHttpClient$Builder: accumulated interceptor lists.
    OkHttpBuilder {
        interceptors: Vec<JValue>,
        network_interceptors: Vec<JValue>,
        /// The lists `interceptors()`/`networkInterceptors()` handed out. They
        /// are live in OkHttp, so once handed out they replace the fields above.
        exposed: [JValue; 2],
        // wasm:
        config: HttpClientConfig,
    },
    /// wasm: eu.kanade.tachiyomi.network.interceptor.RateLimitInterceptor state.
    RateLimiter {
        host: Option<String>,
        permits: usize,
        period_ms: i64,
        timestamps: Vec<i64>,
    },
    /// okhttp3.HttpUrl / HttpUrl$Builder: URL being built.
    HttpUrl(String),
    /// okhttp3.FormBody / FormBody$Builder: name/value pairs.
    FormBody(Vec<(String, String)>),
    /// okhttp3.Request produced by the RequestsKt helpers or Request$Builder.
    Request {
        url: String,
        method: String,
        headers: Vec<(String, String)>,
        body: Option<JValue>,
        // wasm: OkHttp Request.tag(Class/KClass) entries preserved through newBuilder()/build()/interceptors.
        tags: Vec<(String, JValue)>,
    },
    /// okhttp3.Request$Builder under construction.
    RequestBuilder {
        url: String,
        method: String,
        headers: Vec<(String, String)>,
        body: Option<JValue>,
        // wasm:
        tags: Vec<(String, JValue)>,
    },
    /// okhttp3.Headers / Headers$Builder: name/value pairs.
    Headers(Vec<(String, String)>),
    /// okhttp3.Response produced by the host HTTP bridge. `body` is the raw
    /// payload (lossy UTF-8 for text responses); `None` means an empty body.
    /// `prior` is the response before a redirect (Null when there is none).
    Response {
        code: i32,
        message: String,
        headers: Vec<(String, String)>,
        body: Option<Vec<u8>>,
        request: JValue,
        prior: JValue,
        // wasm:
        links: ResponseLinks,
    },
    /// okhttp3.CacheControl and its Builder.
    CacheControl(Box<crate::vm::native::http_cache::CacheControl>),
    /// okhttp3.Cache: a name and a size limit; the entries are in
    /// `Vm::http_cache`.
    Cache {
        dir: String,
        max_size: usize,
        closed: bool,
    },
    /// okhttp dispatcher configuration for synchronous host execution.
    Dispatcher {
        max_requests: i32,
        max_requests_per_host: i32,
    },
    /// kotlin.Result failure marker: holds the wrapped throwable.
    ResultFailure(JValue),
    /// Synchronous kotlinx.coroutines Deferred. `completed` distinguishes an
    /// explicitly completed deferred from an incomplete one; `error` is the
    /// throwable stored by `completeExceptionally` / a failed `async` body.
    Deferred {
        value: JValue,
        error: JValue,
        completed: bool,
    },
    /// Lazy kotlin.sequences.Sequence (generateSequence / lazy operators).
    LazySequence(SeqSource),
    /// kotlin.sequences.SequenceScope: what the block handed over last, and the
    /// continuation that runs it further (null before the block has suspended).
    SequenceScope {
        value: JValue,
        /// Iterator given to `yieldAll`.
        nested: JValue,
        continuation: JValue,
    },
    /// wasm: kotlinx.coroutines CancellableContinuationImpl. `None` until
    /// resumed, so a `null` success value stays distinct from "not resumed".
    CancellableContinuation(Option<Result<JValue, JValue>>),
    /// RxJava 1 Observable/BlockingObservable. Execution is synchronous, but
    /// callable sources and operators remain lazy until the stream is consumed.
    RxObservable {
        values: Vec<JValue>,
        error: JValue,
        callable: JValue,
        operators: Vec<RxOperator>,
    },
    /// java.net.URI (raw string form, parsed on demand).
    URI(String),
    /// java.security.spec.X509EncodedKeySpec (DER bytes).
    X509KeySpec(Vec<u8>),
    /// java.security.PublicKey for RSA (big-endian modulus/exponent).
    RsaPublicKey {
        modulus: Vec<u8>,
        exponent: Vec<u8>,
    },
    /// java.security.KeyFactory (algorithm string only).
    KeyFactory,
    // wasm: EC / ECDH / KeyPair shims (secp256r1 / P-256).
    KeyPairGenerator {
        algo: String,
        curve: String,
    },
    KeyPair {
        public: JValue,
        private: JValue,
    },
    EcGenParamSpec(String),
    AlgorithmParams {
        algo: String,
        curve: Option<String>,
    },
    EcParamSpec(String),
    EcCurve(String),
    EcFieldFp(String),
    EcPoint {
        x: Vec<u8>,
        y: Vec<u8>,
    },
    EcPublicKeySpec {
        x: Vec<u8>,
        y: Vec<u8>,
        curve: String,
    },
    EcPrivateKeySpec {
        s: Vec<u8>,
        curve: String,
    },
    EcPublicKey {
        x: Vec<u8>,
        y: Vec<u8>,
        curve: String,
    },
    EcPrivateKey {
        s: Vec<u8>,
        curve: String,
    },
    KeyAgreement {
        algo: String,
        priv_key: Option<Vec<u8>>,
        shared: Option<Vec<u8>>,
    },
    /// okhttp3.Timeout: configurable timeout values on a call.
    Timeout {
        millis: i64,
    },
    /// wasm: okhttp3.MultipartBody.Builder: the encoded parts so far.
    MultipartBuilder {
        boundary: String,
        media_type: String,
        data: Vec<u8>,
    },
    /// okhttp3.Cookie and its Builder.
    Cookie(Box<CookieData>),
    /// eu.kanade.tachiyomi.source.online.HttpSource: name from its ctor.
    HttpSource {
        name: String,
    },
    /// eu.kanade.tachiyomi.source.model.SManga.
    SManga {
        title: String,
        author: Option<String>,
        artist: Option<String>,
        description: Option<String>,
        genre: Option<String>,
        status: i32,
        thumbnail_url: String,
        url: String,
        update_strategy: JValue,
        initialized: bool,
        memo: JValue,
    },
    /// eu.kanade.tachiyomi.source.model.SChapter.
    SChapter {
        name: String,
        url: String,
        date_upload: i64,
        scanlator: String,
        chapter_number: f32,
        memo: JValue,
    },
    /// eu.kanade.tachiyomi.source.model.Page.
    SPPage {
        index: i32,
        name: String,
        url: String,
        image_url: String,
    },
    /// eu.kanade.tachiyomi.source.model.MangasPage.
    SMangasPage {
        mangas: Vec<JValue>,
        has_next: bool,
    },
    /// Newer Tachiyomi model pairing an updated manga with its chapters.
    SMangaUpdate {
        manga: JValue,
        chapters: JValue,
    },
    /// eu.kanade.tachiyomi.source.model.Filter and its subtypes.
    SFilter {
        name: String,
        state: i32,
        is_checked: bool,
        children: Vec<JValue>,
        options: Vec<JValue>,
        text_value: String,
    },
    /// Filter.Sort.Selection value object.
    SortSelection {
        index: i32,
        ascending: bool,
    },
    /// eu.kanade.tachiyomi.source.model.FilterList.
    SFilterList(Vec<JValue>),
    /// kotlin.time.Duration value-class payload (nanoseconds).
    Duration(i64),
    /// org.jsoup parsed document. Payloads mirror the jsoup-compatible layer
    /// in rakuyomi's `html_element.rs`: `dom_query` documents with stable
    /// per-document node ids (a node id is only meaningful inside its own
    /// document tree).
    #[cfg(feature = "jsoup")]
    JsoupDoc(JsoupDocRef),
    /// org.jsoup single element: (document, node id).
    #[cfg(feature = "jsoup")]
    JsoupElement {
        doc: JsoupDocRef,
        id: dom_query::NodeId,
    },
    /// org.jsoup Elements: (document, node ids).
    #[cfg(feature = "jsoup")]
    JsoupElements {
        doc: JsoupDocRef,
        ids: Vec<dom_query::NodeId>,
    },
    /// kotlin Lazy wrapper holding the initializer function (Function0).
    Lazy(JValue),
    /// kotlin Pair (two elements).
    Pair(JValue, JValue),
    /// kotlin Triple (three elements).
    Triple(JValue, JValue, JValue),
    /// kotlin.ranges.IntRange (current, last) — the cursor doubles as iterator
    /// position for IntIterator subclasses.
    IntRange(i32, i32),
    /// kotlin.ranges.IntProgression (first, last, step).
    IntProgression(i32, i32, i32),
    /// kotlin.ranges.CharRange (first, last), chars as u16 code units.
    CharRange(i32, i32),
    /// kotlin.ranges.LongRange (first, last).
    LongRange(i64, i64),
    /// kotlin.ranges.ComparableOpenEndRange (start, endExclusive).
    // wasm:
    ComparableOpenEndRange {
        start: JValue,
        end_exclusive: JValue,
    },
    /// kotlin.text.HexFormat (and its Builder — the builder mutates the
    /// same state until `build()` snapshots it).
    HexFormat(HexFormatState),
    /// kotlin.text.HexFormat$BytesHexFormat$Builder — holds a reference to
    /// the outer Builder/HexFormat so its setters mutate the shared state.
    HexFormatBytesBuilder(JValue),
    /// Array descriptor stored on a Class instance of an array type.
    ArrayDesc(ArrayData),
    /// kotlinx.serialization JsonElement tree node (JsonObject/JsonArray/
    /// JsonPrimitive/JsonNull objects).
    Json(JsonVal),
    /// kotlinx.serialization decoder state over a JsonElement node.
    JsonDecoder {
        element: JValue,
        members: Option<Vec<(String, JValue)>>,
        index: i32,
        /// SerializersModule attached to the Json that started the decode,
        /// used by `PolymorphicSerializer.deserialize`.
        module: Option<JValue>,
        /// Json configuration attached to the Json that started the decode.
        config: JsonConfig,
    },
    /// kotlin.Lazy (SynchronizedLazyImpl): memoized Function0.
    KotlinLazy {
        f: JValue,
        value: Option<JValue>,
        evaluating: bool,
    },
    /// kotlinx.serialization PolymorphicSerializer (base class KClass).
    Polymorphic {
        base: JValue,
    },
    /// kotlinx.serialization SerializersModule: polymorphic base -> (subclass
    /// KClass, serializer, defaultDeserializer lambda) registrations.
    SerializersModule {
        polys: Vec<(JValue, Vec<(JValue, JValue)>, Option<JValue>)>,
    },
    /// kotlinx.serialization Json instance (and JsonBuilder state) carrying
    /// an optional SerializersModule and JsonConfig.
    JsonWithModule {
        module: Option<JValue>,
        config: JsonConfig,
    },
    /// kotlinx.serialization encoder state for one JSON value. Structured
    /// serializers append descriptor-named members before `endStructure`.
    JsonEncoder {
        value: Option<JsonVal>,
        elements: Vec<(String, JsonVal)>,
    },
    /// JsonEncoder carrying the Json configuration (encodeDefaults, explicitNulls).
    JsonEncoderWithConfig {
        value: Option<JsonVal>,
        elements: Vec<(String, JsonVal)>,
        config: JsonConfig,
    },
    /// kotlinx.serialization.protobuf encoder: the message so far.
    ProtoEncoder(Vec<u8>),
    /// kotlinx.serialization.protobuf decoder over parsed wire fields.
    ProtoDecoder {
        /// All fields in wire order: (field number, value).
        fields: Vec<(u32, WireValue)>,
        /// Index of the next unconsumed entry in `fields`.
        cursor: usize,
        /// Field number of the entry consumed by the last
        /// `decodeElementIndex` call, awaiting element decode.
        cur_field: Option<u32>,
        cur_val: Option<WireValue>,
    },
    /// kotlinx.serialization PluginGeneratedSerialDescriptor.
    SerialDescriptor {
        name: String,
        elements: Vec<String>,
        /// Per-element annotation objects (pushed via `pushAnnotation` right
        /// after `addElement`), used by the protobuf decoder to map wire
        /// field numbers (@ProtoNumber) back to descriptor indexes.
        element_annotations: Vec<Vec<JValue>>,
        /// wasm: per-element `isOptional` flag from the serialization plugin,
        /// i.e. whether the property has a default value.
        optional: Vec<bool>,
        // wasm: SerialKind class descriptor & owning serializer for getKind/getElementDescriptor.
        kind_desc: &'static str,
        owner: JValue,
    },
    /// Marker descriptor wrapping another descriptor to report `isNullable == true`.
    NullableSerialDescriptor {
        inner: JValue,
    },
    /// wasm: ReferenceArraySerializer(elementClass, elementSerializer).
    ReferenceArraySerializer {
        class: JValue,
        child: JValue,
    },
    /// wasm: PairSerializer / TripleSerializer component serializers.
    TupleSerializer(Vec<JValue>),
    /// kotlinx.serialization JsonElement serializer marker.
    JsonElementSerializer,
    /// kotlinx.serialization EnumSerializer (constants in order + serial
    /// names).
    EnumSerializer {
        values: Vec<JValue>,
        names: Vec<String>,
    },
    /// kotlinx.serialization JsonTransformingSerializer(tSerializer).
    JsonTransformingSerializer {
        inner: JValue,
    },
    /// kotlinx.serialization ArrayListSerializer(elementSerializer).
    ArrayListSerializer {
        child: JValue,
    },
    /// kotlinx.serialization LinkedHashMapSerializer(keySerializer, valueSerializer).
    LinkedHashMapSerializer {
        key: JValue,
        value: JValue,
    },
    /// StringSerializer / IntSerializer / LongSerializer singleton marker.
    PrimitiveSerializer(PrimitiveSerializerKind),
    /// `BuiltinSerializersKt.getNullable(inner)` wrapper serializer.
    NullableSerializer {
        inner: JValue,
    },
}

/// app.cash.quickjs.QuickJs host state: one rquickjs runtime/context plus the
/// compiled-script token registry (`compile` returns the token; `execute`
/// replays the stored source since QuickJS bytecode export is not exposed).
#[cfg(feature = "quickjs")]
pub struct QuickJsHost {
    pub rt: std::rc::Rc<rquickjs::Runtime>,
    pub ctx: std::rc::Rc<rquickjs::Context>,
    pub next: std::cell::RefCell<u64>,
    pub scripts: std::cell::RefCell<std::collections::HashMap<Vec<u8>, (String, String)>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClassOrPrim {
    Class(u32),
    /// Primitive descriptor for `Integer.TYPE`-style class constants.
    Primitive(u8),
}

#[derive(Debug, Clone)]
pub enum IterKind {
    List {
        list: u32,
        idx: usize,
        /// The list's length when it was last looked at.
        len: usize,
    },
    MapEntries {
        map: u32,
        idx: usize,
    },
    MapKeys {
        map: u32,
        idx: usize,
    },
    MapValues {
        map: u32,
        idx: usize,
    },
    Set {
        set: u32,
        idx: usize,
    },
    #[cfg(feature = "jsoup")]
    Jsoup {
        doc: JsoupDocRef,
        ids: Vec<dom_query::NodeId>,
        idx: usize,
    },
}

#[derive(Debug, Clone)]
pub struct MatcherState {
    pub pattern: fancy_regex::Regex,
    pub text: String,
    pub pos: usize,
    /// (start, end) of the most recent find()/matches().
    pub last: Option<(usize, usize)>,
    /// Capture groups of the most recent find()/matches(): index 0 is the
    /// whole match, then one entry per capturing group (None = unmatched).
    /// Empty when the state was built without group information.
    pub groups: Vec<Option<(usize, usize)>>,
}

/// kotlin.text.HexFormat configuration. The `BytesHexFormat$Builder` shares
/// the same state struct; the prefix/separator live in the byte sub-format.
#[derive(Clone)]
pub struct HexFormatState {
    pub uppercase: bool,
    pub byte_prefix: String,
    pub byte_separator: String,
}

/// A heap object. `class` is a class id; `fields` holds interpreted fields by
/// resolved offset; `native` carries the Rust-side payload for shim classes.
#[derive(Clone)]
pub struct JObject {
    pub class: u32,
    pub fields: Vec<JValue>,
    pub native: Option<Native>,
}

impl std::fmt::Debug for JObject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JObject")
            .field("class", &self.class)
            .field("fields", &self.fields)
            .field("native", &self.native.as_ref().map(std::mem::discriminant))
            .finish()
    }
}

impl JObject {
    /// Appends every object id referenced from this object (fields plus any
    /// JValue held inside a native payload) to `out`. Used by the mark phase
    /// of [`Arena::gc`].
    pub(crate) fn collect_refs(&self, out: &mut Vec<u32>) {
        for f in &self.fields {
            if let JValue::Obj(o) = f {
                out.push(*o);
            }
        }
        if let Some(n) = &self.native {
            n.collect_refs(out);
        }
    }
}

impl Native {
    pub(crate) fn collect_refs(&self, out: &mut Vec<u32>) {
        let push = |v: Option<&JValue>, out: &mut Vec<u32>| {
            if let Some(JValue::Obj(o)) = v {
                out.push(*o);
            }
        };
        let push_all = |v: &[JValue], out: &mut Vec<u32>| {
            for f in v {
                if let JValue::Obj(o) = f {
                    out.push(*o);
                }
            }
        };
        match self {
            Native::Array(ArrayData::Obj(v)) => push_all(v, out),
            Native::Base64(_) => {}
            Native::Comparator { selectors, .. } => push_all(selectors, out),
            Native::SealedSerializer {
                classes,
                serializers,
                ..
            } => {
                push_all(classes, out);
                push_all(serializers, out);
            }
            Native::ComparatorOp(ComparatorOp::Then(a, b)) => push_all(&[*a, *b], out),
            Native::ComparatorOp(ComparatorOp::Reversed(a)) => push(Some(a), out),
            Native::ComparatorOp(_) => {}
            Native::KotlinxSemaphore { .. } => {}
            // ProtoDecoder holds no JValue references (only wire data).
            Native::ProtoDecoder { .. } | Native::ProtoEncoder(_) => {}
            Native::Throwable { cause, .. } => push(Some(cause), out),
            Native::ResultFailure(t) => push(Some(t), out),
            Native::Deferred {
                value, error, ..
            } => {
                push(Some(value), out);
                push(Some(error), out);
            }
            Native::LazySequence(source) => match source {
                SeqSource::Seed { seed, next } => {
                    push(Some(seed), out);
                    push(Some(next), out);
                }
                SeqSource::Generator { next } => push(Some(next), out),
                SeqSource::Block { block } => push(Some(block), out),
                SeqSource::Upstream { upstream, op } => {
                    push(Some(upstream), out);
                    match op {
                        SeqOp::Map(f)
                        | SeqOp::MapIndexed(f)
                        | SeqOp::MapNotNull(f)
                        | SeqOp::Filter(f)
                        | SeqOp::FilterNot(f)
                        | SeqOp::TakeWhile(f) => push(Some(f), out),
                        SeqOp::FilterNotNull | SeqOp::Take(_) | SeqOp::Drop(_) => {}
                    }
                }
            },
            Native::SequenceScope {
                value,
                nested,
                continuation,
            } => push_all(&[*value, *nested, *continuation], out),
            Native::CancellableContinuation(result) => {
                push(result.as_ref().map(|(Ok(v) | Err(v))| v), out);
            }
            Native::RxObservable {
                values,
                error,
                callable,
                operators,
            } => {
                push_all(values, out);
                push(Some(error), out);
                push(Some(callable), out);
                for operator in operators {
                    match operator {
                        RxOperator::Map(callback)
                        | RxOperator::FlatMap(callback)
                        | RxOperator::DoOnNext(callback)
                        | RxOperator::OnErrorReturn(callback)
                        | RxOperator::OnErrorResumeNext(callback)
                        | RxOperator::DoOnTerminate(callback) => push(Some(callback), out),
                        RxOperator::ToList => {}
                    }
                }
            }
            Native::List(v) | Native::Set(v) | Native::ArrayDeque(v) => push_all(v, out),
            Native::Map(v) => {
                for (k, val) in v {
                    push(Some(k), out);
                    push(Some(val), out);
                }
            }
            #[cfg(feature = "kotlin")]
            Native::SeqIter { iter, peeked } => {
                iter.collect_object_ids(out);
                if let Some(Some(JValue::Obj(id))) = peeked {
                    out.push(*id);
                }
            }
            Native::Iter(k) => match k {
                IterKind::List { list, .. } => out.push(*list),
                IterKind::MapEntries { map, .. }
                | IterKind::MapKeys { map, .. }
                | IterKind::MapValues { map, .. } => out.push(*map),
                IterKind::Set { set, .. } => out.push(*set),
                #[cfg(feature = "jsoup")]
                IterKind::Jsoup { .. } => {}
            },
            Native::MapEntry {
                map, key, value, ..
            } => {
                out.push(*map);
                push_all(&[*key, *value], out);
            }
            Native::OkioOutputStream(buffer) => out.push(*buffer),
            Native::Lazy(v) => push(Some(v), out),
            Native::KotlinLazy { f, value, .. } => {
                push(Some(f), out);
                if let Some(v) = value {
                    push(Some(v), out);
                }
            }
            Native::Thread { runnable, .. } => push(Some(runnable), out),
            Native::Pair(a, b) => {
                push(Some(a), out);
                push(Some(b), out);
            }
            Native::ComparableOpenEndRange {
                start,
                end_exclusive,
            } => {
                push(Some(start), out);
                push(Some(end_exclusive), out);
            }
            Native::HexFormat(_) => {}
            Native::HexFormatBytesBuilder(parent) => push(Some(parent), out),
            Native::Triple(a, b, c) => {
                push(Some(a), out);
                push(Some(b), out);
                push(Some(c), out);
            }
            Native::OkHttpBuilder {
                interceptors,
                network_interceptors,
                exposed,
                config,
            } => {
                push_all(interceptors, out);
                push_all(network_interceptors, out);
                push_all(exposed, out);
                push_all(&config.refs(), out);
            }
            Native::OkHttpClient {
                interceptors,
                network_interceptors,
                config,
            } => {
                push_all(interceptors, out);
                push_all(network_interceptors, out);
                push_all(&config.refs(), out);
            }
            Native::Call {
                request, client, ..
            } => {
                push(Some(request), out);
                push(Some(client), out);
            }
            Native::Chain {
                interceptors,
                request,
                call,
                ..
            } => {
                push_all(interceptors, out);
                push(Some(request), out);
                push(Some(call), out);
            }
            Native::ResponseBuilder {
                body,
                request,
                prior,
                links,
                ..
            } => {
                push(body.as_ref(), out);
                push(request.as_ref(), out);
                push(prior.as_ref(), out);
                push(Some(&links.cache), out);
                push(Some(&links.network), out);
            }
            Native::Request { body, tags, .. } => {
                push(body.as_ref(), out);
                for (_, v) in tags {
                    push(Some(v), out);
                }
            }
            Native::RequestBuilder { body, tags, .. } => {
                push(body.as_ref(), out);
                for (_, v) in tags {
                    push(Some(v), out);
                }
            }
            Native::Response {
                request,
                prior,
                links,
                ..
            } => {
                push(Some(request), out);
                push(Some(prior), out);
                push(Some(&links.cache), out);
                push(Some(&links.network), out);
            }
            // wasm: trace KeyPair public/private key references.
            Native::KeyPair { public, private } => {
                push(Some(public), out);
                push(Some(private), out);
            }
            Native::SManga {
                update_strategy,
                memo,
                ..
            } => {
                push(Some(update_strategy), out);
                push(Some(memo), out);
            }
            Native::SChapter { memo, .. } => push(Some(memo), out),
            Native::SMangasPage { mangas, .. } => push_all(mangas, out),
            Native::SMangaUpdate { manga, chapters } => {
                push(Some(manga), out);
                push(Some(chapters), out);
            }
            Native::SFilter { children, .. } => push_all(children, out),
            Native::SFilterList(v) => push_all(v, out),
            Native::Polymorphic { base } => push(Some(base), out),
            Native::SerializersModule { polys } => {
                for (base, subs, default) in polys {
                    push(Some(base), out);
                    for (_, serializer) in subs {
                        push(Some(serializer), out);
                    }
                    if let Some(d) = default {
                        push(Some(d), out);
                    }
                }
            }
            Native::JsonWithModule { module, .. } => {
                if let Some(module) = module {
                    push(Some(module), out);
                }
            }
            Native::NullableSerialDescriptor { inner } => push(Some(inner), out),
            Native::NullableSerializer { inner } => push(Some(inner), out),
            Native::EnumSerializer { values, .. } => push_all(values, out),
            Native::SerialDescriptor {
                owner,
                element_annotations,
                ..
            } => {
                push(Some(owner), out);
                for annotations in element_annotations {
                    push_all(annotations, out);
                }
            }
            Native::Json(_)
            | Native::JsonEncoder { .. }
            | Native::JsonEncoderWithConfig { .. }
            | Native::JsonElementSerializer
            | Native::PrimitiveSerializer(_) => {}
            Native::JsonDecoder {
                element, members, ..
            } => {
                push(Some(element), out);
                if let Some(m) = members {
                    for (_, v) in m {
                        push(Some(v), out);
                    }
                }
            }
            Native::ArrayListSerializer { child } => push(Some(child), out),
            Native::JsonTransformingSerializer { inner } => push(Some(inner), out),
            Native::ReferenceArraySerializer { class, child } => {
                push(Some(class), out);
                push(Some(child), out);
            }
            Native::TupleSerializer(children) => push_all(children, out),
            Native::LinkedHashMapSerializer { key, value } => {
                push(Some(key), out);
                push(Some(value), out);
            }
            Native::Intent { extras, .. } => {
                for (_, value) in extras {
                    push(Some(value), out);
                }
            }
            Native::Activity { intent, .. } => push(Some(intent), out),
            Native::Preference {
                key,
                title,
                summary,
                default_value,
                entries,
                entry_values,
                on_click,
                ..
            } => {
                push(key.as_ref(), out);
                push(title.as_ref(), out);
                push(summary.as_ref(), out);
                push(Some(default_value), out);
                push_all(entries, out);
                push_all(entry_values, out);
                push(on_click.as_ref(), out);
            }
            Native::PreferenceScreen { children, title } => {
                push_all(children, out);
                push(title.as_ref(), out);
            }
            Native::Constructor { .. } | Native::Toast(_) => {}
            Native::ViewGroup { children } => push_all(children, out),
            Native::EditText { on_click, .. } => push(on_click.as_ref(), out),
            Native::DialogButton {
                dialog, on_click, ..
            } => {
                out.push(*dialog);
                push(on_click.as_ref(), out);
            }
            Native::AlertDialogBuilder { view, buttons, .. } => {
                push(view.as_ref(), out);
                for (_, _, listener) in buttons {
                    push(listener.as_ref(), out);
                }
            }
            Native::AlertDialog {
                view,
                buttons,
                on_show,
                ..
            } => {
                push(view.as_ref(), out);
                for (_, _, listener, btn_id) in buttons {
                    push(listener.as_ref(), out);
                    out.push(*btn_id);
                }
                push(on_show.as_ref(), out);
            }
            Native::Canvas { bitmap, .. } => out.push(*bitmap),
            Native::JsonObj(pairs) => {
                for (_, value) in pairs {
                    push(Some(value), out);
                }
            }
            Native::JsonArr(items) => push_all(items, out),
            #[cfg(feature = "quickjs")]
            Native::QuickJs(_) => {}
            #[cfg(feature = "jsoup")]
            Native::JsoupDoc(_) => {}
            #[cfg(feature = "jsoup")]
            Native::JsoupElement { .. } | Native::JsoupElements { .. } => {}
            Native::ArrayDesc(ArrayData::Obj(v)) => push_all(v, out),
            Native::HttpSource { .. }
            | Native::Str(_)
            | Native::Array(_)
            | Native::ClassObj(_)
            | Native::StringBuilder(_)
            | Native::IntBox(_)
            | Native::LongBox(_)
            | Native::FloatBox(_)
            | Native::DoubleBox(_)
            | Native::CharBox(_)
            | Native::BoolBox(_)
            | Native::ShortBox(_)
            | Native::ByteBox(_)
            | Native::Enum { .. }
            | Native::Pattern { .. }
            | Native::Matcher(_)
            | Native::MessageDigest { .. }
            | Native::SecureRandom(_)
            | Native::CipherState { .. }
            | Native::Key(_)
            | Native::GcmSpec { .. }
            | Native::PbeKeySpec { .. }
            | Native::Mac { .. }
            | Native::Inflater { .. }
            | Native::Semaphore(_)
            | Native::ZipReader { .. }
            | Native::ZipEntryName(_)
            | Native::BigInt(_)
            | Native::BigDecimal { .. }
            | Native::ByteBuffer { .. }
            | Native::PrintStream
            | Native::Random(_)
            | Native::Date(_)
            | Native::Calendar(_)
            | Native::Opaque
            | Native::SharedPreferences(_)
            | Native::SharedPreferencesEditor { .. }
            | Native::Bitmap { .. }
            | Native::Paint { .. }
            | Native::Rect { .. }
            | Native::RectF { .. }
            | Native::File { .. }
            | Native::TimeZone(_)
            | Native::DateFormatter { .. }
            | Native::ParsePosition(_)
            | Native::ReentrantLock { .. }
            | Native::HttpUrl(_)
            | Native::FormBody(_)
            | Native::Headers(_)
            | Native::Cookie(_)
            | Native::MultipartBuilder { .. }
            | Native::Field { .. }
            | Native::AtomicBool(_)
            | Native::AtomicInt(_)
            | Native::CountDownLatch(_)
            | Native::Mutex { .. }
            | Native::LocalDay(_)
            | Native::EpochMillis(_)
            | Native::SortSelection { .. }
            | Native::SPPage { .. }
            | Native::Duration(_)
            | Native::IntRange(..)
            | Native::IntProgression(..)
            | Native::CharRange(..)
            | Native::LongRange(..)
            | Native::ArrayDesc(_)
            | Native::RespBody { .. }
            | Native::RequestBody { .. }
            | Native::ByteArrayInputStream { .. }
            | Native::Reader(_)
            | Native::ByteArrayOutputStream(_)
            | Native::ResourceBundle(_)
            | Native::CacheControl(_)
            | Native::Cache { .. }
            | Native::Dispatcher { .. }
            | Native::URI(_)
            | Native::Timeout { .. }
            | Native::OkioBuf { .. }
            | Native::OkioSink { .. }
            | Native::Type { .. }
            | Native::X509KeySpec(_)
            | Native::RsaPublicKey { .. }
            | Native::KeyFactory
            // wasm: EC / ECDH payloads without JValue references.
            | Native::KeyPairGenerator { .. }
            | Native::EcGenParamSpec(_)
            | Native::AlgorithmParams { .. }
            | Native::EcParamSpec(_)
            | Native::EcCurve(_)
            | Native::EcFieldFp(_)
            | Native::EcPoint { .. }
            | Native::EcPublicKeySpec { .. }
            | Native::EcPrivateKeySpec { .. }
            | Native::EcPublicKey { .. }
            | Native::EcPrivateKey { .. }
            | Native::KeyAgreement { .. }
            | Native::RateLimiter { .. } => {}
        }
    }
}

/// Simple growing arena with mark-sweep reclamation between top-level calls.
/// Object ids are stable `u32` handles; the garbage collector never moves
/// objects, so handles never dangle — dead objects are handed to a free list
/// and reused by later allocations.
#[derive(Debug, Default)]
pub struct Arena {
    pub objects: Vec<JObject>,
    free: Vec<u32>,
    /// Set by every write to an existing object, see [`Arena::drop_boxes`].
    pub(crate) touched: bool,
}

impl Arena {
    pub fn alloc(&mut self, class: u32, fields: Vec<JValue>, native: Option<Native>) -> u32 {
        if let Some(f) = self.free.pop() {
            self.objects[f as usize] = JObject {
                class,
                fields,
                native,
            };
            return f;
        }
        let id = self.objects.len() as u32;
        self.objects.push(JObject {
            class,
            fields,
            native,
        });
        id
    }

    pub fn get(&self, id: u32) -> Option<&JObject> {
        self.objects.get(id as usize)
    }

    /// Frees what a comparator left behind, objects `start..`, so that sorting a
    /// long list does not fill the memory: nothing is collected during a call.
    /// Only boxed primitives are, and only if no object was written to since
    /// `touched` was reset, as then nobody can refer to them.
    pub(crate) fn drop_boxes(&mut self, start: usize) {
        let is_box = |object: &JObject| {
            matches!(
                object.native,
                Some(
                    Native::IntBox(_)
                        | Native::LongBox(_)
                        | Native::FloatBox(_)
                        | Native::DoubleBox(_)
                        | Native::BoolBox(_)
                        | Native::CharBox(_)
                )
            )
        };
        if !self.touched && self.free.is_empty() && self.objects[start..].iter().all(is_box) {
            self.objects.truncate(start);
        }
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut JObject> {
        self.touched = true;
        self.objects.get_mut(id as usize)
    }

    pub(crate) fn forget_free(&mut self) {
        self.free.clear();
    }

    /// Returns a slot to the free list for reuse by a later [`Arena::alloc`].
    pub(crate) fn reclaim(&mut self, id: u32) {
        let object = &mut self.objects[id as usize];
        object.fields = Vec::new();
        object.native = None;
        self.free.push(id);
    }

    pub fn live_count(&self) -> usize {
        self.objects.len() - self.free.len()
    }
}

