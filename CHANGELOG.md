# Changelog

All notable changes to `dexvm-wasm` are documented here.
The GitHub Release workflow automatically extracts the matching `## vX.Y.Z` section from this file as the release notes.

## v0.2.14

### Mihon Source Compatibility (P0)
- **Host JS engines & Mihon Network / Utility APIs**:
  - Added `eu.kanade.tachiyomi.network.JavaScriptEngine` (`<init>(Context)`, `evaluate(String, Continuation)`) and `com.squareup.duktape.Duktape` (`create`, `evaluate`, `close`) backed by `host.eval_js`.
  - Added `NetworkHelper.getCloudflareClient()` and `RequestsKt.PUT` / `DELETE` (including `$default` overloads).
  - Added `RateLimitInterceptorKt.rateLimit` and `SpecificHostRateLimitInterceptorKt.rateLimitHost` (`TimeUnit` and Kotlin `Duration` overloads, with inline-class mangling fallback in method resolution) backed by a real sliding-window `RateLimitInterceptor` routed through WASI `poll_oneoff` / host `sleep`.
  - Added `eu.kanade.tachiyomi.util.PkceUtil.INSTANCE` and `generateCodeVerifier()`.
- **Model Fields & URL Ops**:
  - Exposed `Manga.updateStrategy` (`ALWAYS_UPDATE` / `ONLY_FETCH_ONCE`, adding `UpdateStrategy.ALWAYS_UPDATE`) and `Chapter.chapterNumber` (default `-1.0`, fixing Dalvik IEEE-754 float-bits decoding in `SChapter.setChapter_number`).
  - Exposed `sources[].homeUrl` (`HttpSource.getHomeUrl()`) and added `homeUrl`, `mangaUrl`, and `chapterUrl` bridge ops.
- **Manifest `<meta-data>` & App Icon**:
  - Binary `AndroidManifest.xml` parser now extracts `versionCode` and `<application><meta-data>` entries, exposing `nsfw` (derived from `tachiyomix.contentWarning` / `tachiyomi.extension.nsfw`), `contentWarning`, `extensionLib`, `sourceClass`, `sourceFactory`, and `metaData` on `open.manifest` (and `sources[].nsfw`).
  - Added `icon` bridge op returning `{ bytes, mime, base64 }` from the APK launcher icon.
- **`ResolvableSource` (ext-lib 1.5+)**:
  - Added `ResolvableSource` & `UriType` (`Manga` / `Chapter` / `Unknown`) shims, `sources[].resolvable: boolean`, and `resolveUri` op (`{ type, manga?, chapter? }`).

### OkHttp & Diagnostics Fixes
- **`Response.Builder.<init>()V`, `ResponseBody.contentType()`, and direct native `javaStack`** (fixes `zh.hikarinagi` v1.6.5 `fetchImage` AES-256-GCM decryption & 404 stack traces):
  - Added `Lokhttp3/Response$Builder;.<init>()V`, `addHeader`, and `ResponseBody` `MediaType` propagation to `Response` `Content-Type`.

### Tests
- Added `test/v0214.test.mjs` and `test/p0.test.mjs`: all fixture APKs and 70/70 unit tests passing.

## v0.2.13

### Serialization Fixes
- **`JsonNull` as `JsonPrimitive`** (fixes H-Comic `zh.hcomic` v1.6.3 `popular` on SvelteKit devalue payloads containing JSON `null`):
  - `JsonElementKt.getJsonPrimitive` now accepts `JsonNull` (matching kotlinx.serialization where `object JsonNull : JsonPrimitive()`).
  - `JsonPrimitive.getContent()` now returns `"null"` for `JsonNull` (while `getContentOrNull()` continues returning `null` and `isString()` returns `false`).

### Tests
- Added offline regression suite `test/v0213.test.mjs` and fixture `tachiyomi-zh.hcomic-v1.6.3.apk` (covering `JsonNull` as `JsonPrimitive` and `zh.jinmantiantang` v1.6.66 `pages` fallback): 30/30 fixtures and 61/61 unit tests passing.

## v0.2.12

### Diagnostics
- **`DexvmError.javaStack` on uncaught Java exceptions**:
  - Captures unwound Java bytecode frames (`at class.method:0x<pc>`) and native throw origins (`at [native] <descriptor>::<method>`) across nested native-to-bytecode re-entries, attaching `error.javaStack` in the bridge response whenever a Java exception escapes uncaught.

### VM / Android / OkHttp / Crypto Fixes
- **`android.preference.PreferenceManager` & `androidx.preference.PreferenceManager`** (fixes MangaDex `all.mangadex` `zh-Hant` `latest`):
  - Added `getDefaultSharedPreferences(Context)`, `getDefaultSharedPreferencesName(Context)` (`"dexvm.extension_preferences"`), and `getDefaultSharedPreferencesMode()` (`0`), sharing the existing `SharedPreferences` store.
- **OkHttp `HttpUrl$Builder.<init>()V`, `CancellationException`, and `Cipher.init` null `AlgorithmParameterSpec`** (fixes 禁漫天堂 `zh.jinmantiantang` v1.6.66 `popular` / `latest` / `search`):
  - Registered `Lokhttp3/HttpUrl$Builder;.<init>()V` (initializing payload to `Native::HttpUrl("http://")`) and made `HttpUrl$Builder.scheme()` case-insensitive.
  - Registered `Ljava/util/concurrent/CancellationException;` (extending `Ljava/lang/IllegalStateException;`).
  - Updated `javax.crypto.Cipher.init(int, Key, AlgorithmParameterSpec)` to accept a `null` `AlgorithmParameterSpec` (delegating to `init(int, Key)` for ECB mode).

### Tests
- Added offline regression suite `test/v0212.test.mjs` and fixture `tachiyomi-zh.jinmantiantang-v1.6.66.apk`: 29/29 fixtures and 59/59 unit tests passing.

## v0.2.11

### New Bridge Ops & Response Fields
- **`sources[].configurable: boolean`**: Reports whether each source implements `eu.kanade.tachiyomi.source.ConfigurableSource` by inspecting its class/interface hierarchy (never invokes `setupPreferenceScreen`).
- **`preferences` clickable items & strict error propagation**:
  - `Preference` nodes with an `OnPreferenceClickListener` now include `clickable: true`.
  - Exceptions thrown inside `setupPreferenceScreen` / `createPreferenceScreen` now propagate as errors (`uncaught …`) instead of being swallowed into `[]`.
- **`clickPreference` op** (`{ handle, sourceId, key }`):
  - Executes the preference's `OnPreferenceClickListener` and captures any shown `AlertDialog` and `Toast` messages:
    `{ dialog?: { id, title, message, fields: [{ id, hint, text, password }], buttons: [{ which, text }] }, toasts: [string] }`.
  - Recursively expands `ViewGroup` / `LinearLayout` children to extract `EditText` fields and detects `password` from Android `inputType`.
- **`dialogAction` op** (`{ handle, dialogId, which, fields }`):
  - Writes field text back into the corresponding `EditText` views and triggers the requested button (`which`: `-1` positive / `-2` negative / `-3` neutral).
  - Honors overridden `View.OnClickListener` installed via `dialog.getButton(which).setOnClickListener` inside `setOnShowListener`; falls back to the Builder's `DialogInterface.OnClickListener` with automatic dismiss.
  - Returns `{ dismissed: boolean, dialog?: ..., toasts: [string] }`. SharedPreferences edits made by listeners are visible in `exportPrefs` and reflected in subsequent `preferences` calls.

### VM / Kotlin / Android Native Additions
- **Kotlin `..<` (`RangesKt.rangeUntil`) & `OpenEndRange`** (fixes `zh.xipimanhua` 1.6.3 `pages`):
  - Implemented `RangesKt.rangeUntil(Comparable, Comparable)` returning `ComparableOpenEndRange` (`contains`, `getStart`, `getEndExclusive`, `isEmpty`).
  - Added `rangeUntil` and `OpenEndRange` support for `IntRange`, `LongRange`, `CharRange`, `Float`, `Double`, plus `RangesKt.until(CC)`, covariant `getStart`/`getEndInclusive`/`getEndExclusive` signatures, and `MIN_VALUE` overflow guards.
  - Added `Comparable.compareTo(Object)` bridge methods on `BigInteger` and `BigDecimal`.
- **Reflection & Headless Dialog UI** (fixes `zh.hanabimanga` 1.6.8 `preferences` login dialog):
  - Added `Class.getConstructor` / `getDeclaredConstructor` / `Constructor.newInstance` and `androidx.preference.Preference.<init>(Context)`.
  - Added shims for `AlertDialog`, `AlertDialog$Builder`, `DialogInterface`, `LinearLayout`, `ViewGroup`, `EditText`, `TextView`, `Button`, `View.setLayoutParams`, `SpannableStringBuilder`, `DisplayMetrics`, `Window`, and `Toast` capture.

### Documentation & Compatibility
- Documented why `async` / `awaitAll` HTTP requests execute sequentially on the current synchronous `host.http` wasm32-wasip1 architecture in `COMPAT.md`.
- Updated `README.md` with `sources[].configurable`, `clickable`, `clickPreference`, and `dialogAction`.

### Tests
- Added offline regression suite `test/v0211.test.mjs` and fixtures (`zh.xipimanhua` 1.6.3, `zh.hanabimanga` 1.6.8): 28/28 fixtures and 55/55 unit tests passing.

## v0.2.10

- **KeiSource filter fetching & caching** (fixes GoDa `zh.baozimhorg` 1.6.39 `filters`/`search`): supports `supportsFilterFetching`, suspend `fetchFilterData()`, `getFilterList(JsonElement?)` (with `null` fallback on failure), and per-handle caching shared between `filters` and `search`.
- **In-memory VFS for `getCacheDir()` on WASI**: avoids `unreachable` trap from missing WASI filesystem preopens.
- **Serialization & VM fixes**: added `LinkedHashMapSerializer` `encodeToJsonElement`/`decodeFromJsonElement` (`toJsonElement()` / `parseAs<Map<String, String>>()`), fixed `MoveException` handling.
- **Idempotent `preferences`**: allocates a fresh `PreferenceScreen` per call with real class names in `kind` instead of accumulating wrapper nodes.
