# Changelog

All notable changes to `dexvm-wasm` are documented here.
The GitHub Release workflow automatically extracts the matching `## vX.Y.Z` section from this file as the release notes.

## v0.2.22

### OkHttp
- `response.request.url` now uses the host's `finalUrl` when a redirect changed it; jsoup `document.location()` and `absUrl` follow the new URL as well. A reply without a differing `finalUrl` behaves as before.
- In-memory HTTP cache (8 MB LRU, VM lifetime): GET 200 only; `max-age` / `Expires`; `no-store` not stored; `no-cache` revalidates; `Vary` keys; HTTP-date; per-client `Cache`; `.cache(null)` disables; `FORCE_CACHE` / `FORCE_NETWORK`; application interceptors stay outside, network interceptors are skipped on a hit (`networkResponse` null, `cacheResponse` set); `CacheControlInterceptor` rewrites count; redirect targets and POST invalidation match OkHttp.
- OkHttp parity tests added (redirects, interceptors, cache, cookies, multipart, auth, URLs) and run on the JVM in CI.

### VM / library parity
- Linkage errors are catchable (`NoClassDefFoundError`, `NoSuchMethodError`, `NoSuchFieldError`) plus a warning instead of aborting the operation.
- Host-shim supertypes are taken from the real JDK/Kotlin/OkHttp/jsoup classes (casts and `instanceof` work); primitive values are boxed at the guest boundary.
- Kotlin collections, lazy `sequence {}`, comparators (fallible merge sort instead of `sort_by` / insertion sort), `Regex` flags and match groups, structural `equals`/`hashCode`/`toString`, `String.format`, `DecimalFormat`, `BigInteger`, `Locale`, `java.util.Random`, `java.time` parsing/formatting/zone tables, `Charset`/`Cipher`/`Digest` exception types, `UTF-16` encodings; `DES` documented.
- kotlinx.serialization rewritten: strict plain `Json` (missing required fields throw `MissingFieldException`, unknown keys rejected), Injekt's `JsonConfig::app()` settings, sealed/inline/pretty JSON, protobuf encoder and nullable decoder, `JsonElementSerializer` descriptor.
- jsoup 1.22 selector engine and pretty-printer: `:root`, `:containsData`, document-order results, `html()`/`outerHtml()` formatting, `<base href>` resolution, selector parse exceptions, XML parser case and self-closing tags, `after`/`before`, `Attributes` iteration, `Jsoup.clean`.
- Performance: string-keyed maps/sets are fast; per-instruction debug formatting removed; method resolution cached; the interpreter budget is per operation (1e9 instructions) and GC runs only between operations once the heap is large; GC free-list double-reuse fixed.
- Android shims fixed/added: `ThreadLocal.initialValue`, `Attributes`, `TreeMap` comparator, `Paint.fontMetrics`/`TextPaint`, `SpannableString`, `Color.rgb/parseColor`, `Canvas.drawRoundRect`, ICU `BreakIterator`/`StringSearch`/`Normalizer2` approximations for projectsuki, `MultiSelectListPreference` values, `FilterList` returns its own list class, protobuf root lists, QuickJS state per engine.
- `android.util.JsonReader` throws `UnsupportedOperationException`; `WebView.addJavascriptInterface` documented unsupported.

### Verification
- Merged gap scanner (`dev/scan-dexvm-gaps.py`): classes, methods, fields, shim supertypes, mangled names, COMPAT.md documented gaps; reports 0 gaps over `zh,all` (301 APKs).
- Self-check census (`dev/live-census.mjs`): 301 extensions on the home network; gaps 0, every suspicious explained; attached as `census-v0.2.22.json`.
- Parity suite (`test/parity.test.mjs`): okhttp, urls, json, html, stdlib, platform, coroutines against the real JVM; only the three differences in `test/parity/known.json` (launch order, cancel, DES).
- Rust unit tests: 176 pass; fixture-only tests still need external fixtures.
- Census compared with v0.2.21: 5 rows looked worse; rerunning each 3 times restored all.mangacrazy to image, while the other four stayed site-side timeouts/429 reproduced by curl (see COMPAT.md "v0.2.22 census reruns").
- Still unsupported (see COMPAT.md): text fonts/Canvas text drawing, WebView UI and `addJavascriptInterface`, `android.util.JsonReader`, Unicode block regex `\p{In...}`, ext-lib 1.7 model members, AVIF images in `tachiyomi.decoder`, `MediaMetadataRetriever` (all.luscious), libarchive (all.jellyfin), SMB/WebDAV/SFTP (all.networkshare), `CharBuffer` tag parser (all.komga), RSA-OAEP keys (all.dlsite), and the silent no-op groups listed in COMPAT.md.

## Unreleased

### Fixes
- `Class.getResource` / `getResourceAsStream` read files embedded in the APK instead of always returning null, and `URL.openStream` / `TextStreamsKt.readBytes(URL)` open them (ported from dexvm 0.2.1). `URL.openStream` on any other URL throws `IOException`.

## v0.2.21

### WebView
- New optional `createDexvm({ webview })` import: `android.webkit.WebView` operations are handed to the host as synchronous JSON calls (see README, "WebView"). Sources built on keiyoushi's `runWebView` now run: `zh.creativecomic`, `zh.bilimanga`, `zh.bookwalkertw`. Without it, constructing a `WebView` throws a catchable `UnsupportedOperationException`.
- Detailed cookies have a new `httpOnly` field. Importing an entry that has already expired deletes that cookie; it used to be ignored.
- `dexvm_bridge.wasm` has two new imports (`host.webview`, `host.has_webview`), so it needs the matching `dexvm-host.js`.
- Not supported yet: `addJavascriptInterface` / `webMessageBridge`, `showToUser` (returns false).

### Main loop
- `Handler.postDelayed` is queued by due time and `removeCallbacks` works; both used to be a direct call. `CompletableDeferred.join` / `await` and timed `CountDownLatch.await` pump the queue and WebView events while they wait.
- `withTimeout` / `withTimeoutOrNull` end a wait inside the block when they expire.
- Awaiting a deferred that nothing can complete throws `IllegalStateException` instead of returning null.
- `Looper.myLooper()` equals `Looper.getMainLooper()` only in main-thread code.
- Queued tasks and pages left open are dropped when the top-level operation ends.

### Fixes
- `Class.forName` throws `ClassNotFoundException` for unknown classes instead of failing the operation.
- **OkHttp**: calling `chain.proceed` again re-runs every later interceptor (retries used to lose headers added there); `OkHttpClient.newBuilder()` keeps the client's interceptors; `Builder.interceptors()` / `networkInterceptors()` are live lists.
- `MediaType.charset()` returns null when no charset is declared instead of UTF-8.
- `Intrinsics.areEqual` treats both internal forms of null as equal.
- Added `Point(int, int)`, `Uri.toString`, `Log.i`, `ConcurrentHashMap.newKeySet`, `ComparisonsKt.minOf`, `ArraysKt.toHashSet`, `ReadWriteProperty`, `Runnable`; `CopyOnWriteArraySet` no longer keeps duplicates.

## v0.2.20

### P0 runtime gaps
- **Kotlin `ArrayDeque.first()` / `last()`**: added (empty deque throws `NoSuchElementException`); fixes core `RateLimit` queues failing on the second request.
- **`kotlin.io.encoding.Base64`**: full shim with `Default` / `Mime` / `UrlSafe` / `Pem`, `PaddingOption` (`PRESENT`, `ABSENT`, `PRESENT_OPTIONAL`, `ABSENT_OPTIONAL`), `withPadding`, `getMime` / `getUrlSafe` / `getPem`, `decode` / `encode` / `encodeToByteArray` and their `$default` overloads. Mime ignores characters outside the alphabet, `PRESENT_OPTIONAL` accepts padded and unpadded input, UrlSafe uses `-_`, and Mime/Pem emit line breaks on encode.
- **`HexExtensionsKt.toHexString`**: added `Int`, `Long`, `ByteArray` (and range) direct/`$default` overloads, zero-padded to the type width by default (`HexFormat.Default`).
- **Typed arrays**: `ArraysKt.plus` (array/element/collection) preserves the receiver array's runtime component type, fixing `Object[] cannot be cast to Pair[]` in `zh.wnacg` filters.
- **`NullableSerializer`**: now implements the `KSerializer` / `SerializationStrategy` / `DeserializationStrategy` hierarchy, fixing the `zh.zaimanhua` cast error.

### P1 API gaps
- **Atomics**: `AtomicsKt.incrementAndFetch`, `fetchAndIncrement`, `decrementAndFetch`, `fetchAndDecrement`, `addAndFetch`, `fetchAndAdd` for `AtomicInteger`.
- **okio**: `GzipSource(Source)` eagerly gunzips its wrapped source.
- **Kotlin reflection**: `KType.getClassifier()`, and `java.lang.Class` is usable as `KClass` / `KClassifier` / `KType`.
- **Kotlin stdlib**: `StringsKt.decodeToString(start, end, throwOnInvalid)` + `$default`; `ComparisonsKt.compareBy(vararg)` / `compareByDescending` and `Comparator.compare`; `RangesKt.coerceAtLeast/coerceAtMost/coerceIn` for `Int`/`Long`/`Float`/`Double`/`Comparable`; `sequence {}` builder with `SequenceScope.yield` / `yieldAll`.
- **Serialization**: `JsonElementKt.getDoubleOrNull`; `ProtoType.type()`.
- **OkHttp / Java**: `MediaType.charset()` / `charset$default()`; `ConcurrentMap.putIfAbsent`; `DayOfWeek.values()` / `getDisplayName(TextStyle, Locale)` with `TextStyle` constants; `Strings.offsetByCodePoints`; `kotlinx.coroutines.sync.Semaphore` (`Semaphore$default`, `acquire`, `release`).
- **Android text page**: `TextPaint(Paint)`, `Paint.hasGlyph(String)`, `SpannableString.setSpan(Object, int, int, int)`, `Typeface.DEFAULT` / `DEFAULT_BOLD` / `create`.

### Cookie persistence
- New detailed cookie format: `{ op: "cookies", detailed: true }` returns `{ cookies: [{ name, value, domain, hostOnly, path, secure, expires }, ...] }`. `cookies` import accepts that array (or `{ cookies: [...] }`) as well as the existing legacy `{ ".host": { name: value } }` format, preserving paths, `Secure`, domain scoping and expiry across worker restarts.

### Tooling / CI
- Added `dev/scan-dexvm-gaps.py <dexvm-src.tar.gz> <apk-cache> <out.json> [lang|*]` to compare DEX method references against native tables parsed from the Rust sources.
- Added a weekly `gap-scan` GitHub Actions workflow that downloads the current keiyoushi `zh,all` APKs, scans them, uploads the JSON report and opens/updates a `gap-scan` issue when the missing-method set changes.
- Added v0.2.20 offline tests for the detailed cookie format and `zh.wnacg` filters.

### Still deferred
- ext-lib 1.7 model members (`SManga.getAltTitles`, `SChapter.getNumber`, `SMangaUpdate` constructors, etc.) are intentionally not added; WebView-based sources, `all.networkshare` SMB and `all.jellyfin` libarchive remain out of scope.

## v0.2.19

### Fixes (v0.2.18 regressions)
- **Infinite sequences**: `Sequence.iterator()` now returns a lazy cursor that pulls one item per `next()` instead of materialising the whole sequence, so `generateSequence(0L) { it + 1 }.first { ... }` (包子 GatekeeperInterceptor) terminates instead of hitting the interpreter budget and trapping.
- **Quoted JSON numbers/booleans**: `Int`, `Long`, `Bool`, `Float` and `Double` deserializers accept string literals such as `"12"` regardless of `isLenient`, matching kotlinx and fixing `Expected int literal but got str(12)` on GoDa, TIBIU and 崩坏3.
- **Cookie Domain**: a `Set-Cookie` whose `Domain` equals the request host is stored domain-scoped again so subdomains receive it (`img.example.com` for `Domain=example.com`); IP hosts remain host-only.

## v0.2.18

### Fixes (second audit pass)
- **Cookie jar**: honours `Path` and `Secure`, keeps same-name cookies on different paths, parses `Max-Age` and HTTP-date `Expires`, stores empty values, and rejects public-suffix `Domain` values.
- **Coroutines / Sequence**: `CompletableDeferred` tracks completion and errors (`await` rethrows, repeated `complete` returns false); `async` captures exceptions into the `Deferred`; child failures in `launch` propagate out of `coroutineScope`/`withContext` (swallowed by `supervisorScope`); `Mutex(locked = true)` and unlocked `unlock()` exceptions; `withTimeout`/`withTimeoutOrNull` check elapsed time; lazy sequences (`generateSequence`, `map`, `filter`, `take`, …) with no 100k cap and sorted `toSortedSet`.
- **jsoup**: case-insensitive attribute lookups (`attr`/`hasAttr`/`absUrl`), `:matches`/`:matchesOwn`, `:eq`/`:lt`/`:gt`, `[attr!=v]`, `[^attr]`, relative combinators `+ ~ >`, case-insensitive class selectors, `:containsData` reading script contents, full `Elements.clone()`, `<br>` newlines in `wholeOwnText`, unified selector path for `is`/`closest`/`not`.
- **JSON / ProtoBuf**: `Json { ignoreUnknownKeys, encodeDefaults, lenient, allowTrailingComma, explicitNulls, ... }` is honoured; nullable wrapper serializer (`getNullable`) with `isNullable` descriptors; `getElementDescriptor` for primitive/enum/list/map; `MapSerializer` decodes keys through the key serializer; wrong scalar types throw catchable `SerializationException`; Java-style double rendering. Missing optional fields still take Kotlin defaults and unknown keys stay lenient by default for compatibility with existing extensions.
- **Java / Android**: signed epoch days for `LocalDate` (pre-1970 dates), month/year arithmetic clamps to month end, `DateTimeFormatter` parses/formats fractional seconds, offsets, English month/day names and AM/PM, concrete default `Locale` with English display names, `BigDecimal.setScale` honours `RoundingMode`, `Bitmap.compress` emits real JPEG (`jpeg-encoder`) and WebP, `Canvas` transforms/clipping/alpha blending, `Math.rint` ties-to-even, signed-zero `Float`/`Double.compare`, `Character` Unicode edge cases, `Uri.getHost` strips userinfo/port, `JSONObject.remove` removes keys.

### Not yet fixed
- `ArrayList.subList` still returns a copy rather than a live view; parsed zoned date-times lose their offset when formatted again; XML serialization lowercases tag names; comment nodes are skipped in `childNodes()`.

## v0.2.17

### Fixes (found by running real extensions and a code audit of the host shims)
- **Madara search**: added `awaitAll(vararg Deferred)`; keyword search failed with `no method awaitAll` on 165 extensions.
- **Mangabz**: `Evaluator.Class`/`Evaluator.Id` were compared against the class descriptor without its trailing `;`, so class names were used as tag names and lists came back empty.
- **XML parsing**: `Parser.xmlParser()` now builds a real XML tree (CDATA, self-closing tags, `<link>` text, `ns|tag` and `*|tag` selectors), and `Jsoup.parse(InputStream, charset, baseUri, Parser)` exists. Fixes SpoilerPlus filters and sitemap/RSS parsing.
- **Charsets**: byte-order marks (UTF-16 pages, e.g. ComicsGate `setting.xml`), ISO-8859-1 bodies, UTF-16/US-ASCII `String` conversion.
- **URLs**: `HttpUrl.host()` strips userinfo, port and IPv6 brackets; `pathSegments` is decoded; `parse` canonicalises scheme/host and adds `/`; query builders encode values and keep fragments; `addQueryParameter` encodes spaces/`&`/`=`/`#`; `queryParameterNames`/`Values`/`query`/`fragment` decode; `username`/`password` setters work; `addPathSegment` handles `.`/`..`. Relative links resolve per RFC 3986 (`?` query, `#` fragment, `//host`, embedded `://`).
- **OkHttp/okio**: header values are trimmed, `MediaType.subtype()` drops parameters, `peekBody(byteCount)` honours the count, `isRedirect` excludes 304, `ByteString.decodeBase64` accepts unpadded/whitespace/URL-safe input, `readByteArray` throws `EOFException`, `FormBody` is sent percent-encoded with a `Content-Type`.
- **JsonArray/JsonPrimitive Companion static fields**, plus `JsonElement` `toString`/`equals`/`hashCode`, surrogate-pair `\u` escapes, catchable JSON decode errors and unknown enums, `isElementOptional`.
- **Kotlin**: `Regex.replace`/`replaceFirst` use Java replacement syntax (`$1x`, `\$`); `matches`/`matchEntire` are anchored; `find`/`findAll` honour `startIndex` (overlap, UTF-16 bounds); optional match groups are `null`; `mapOf`/`toMap` de-duplicate keys; `listOf(null)` keeps the element; `append(builder, array)` handles non-strings; `toIntOrNull` does not trim; `lines()` keeps the trailing empty line; `trimIndent` matches Kotlin; `joinToString(limit = 0)`; `coerceIn` on an empty range throws; `roundToInt`/`roundToLong` follow `Math.round`; `String.replace(ignoreCase)` fixes; Turkish `toLowerCase`/`toUpperCase`; `String.matches` anchored; `String.format` positional `%1$s` and `%b`; `SimpleDateFormat` parses `SSS`, zones, English month names and two-digit years.
- **jsoup**: comma-separated selectors (including several `:contains`), case-insensitive `hasClass`, `isBlock` uses the full block tag set, `Elements.text`/`eachText`/`html`/`select`/`eachAttr`, whitespace-normalised `TextNode.text()`, `<br>` newlines in `wholeText`, `Element.data()`.
- **New native APIs** for gaps found across all 1834 extensions: `TimeSource.Monotonic`/`TimeMark` and `Duration` arithmetic, `Headers.values`, `StringsKt.single`, `removeSurrounding(prefix, suffix)`, `Iterable.minus(element)`, `reversedArray(ByteArray)`, `Grouping.eachCount`, `CRC32`, `Buffer.write(Buffer, long)`, `Instant.now`/`plus`, `LocalDateTime.getYear`, `ZoneOffset.ofHours`, `Year`, `JsonObject.keySet`, `Element.className`, `Locale.FRENCH`/`ITALIAN` and companion objects.

### Tests
- Added `test/v0217.test.mjs` and fixtures `en.mangasushi` v1.6.72, `zh.mangabz` v1.6.3, `ja.spoilerplus` v1.6.3; `test/run.mjs apks` now reports APKs without a matching source as `SKIP`.

## v0.2.16

### Fixes
- **Regex groups**: a capturing group equal to the whole match was dropped, shifting every later group. `Regex("(\\d+)(k)?").find("12")` returned two `groupValues` instead of three; `all.webtoons` v1.6.9 failed on most detail pages with `IndexOutOfBoundsException: Index 2`.
- **`JsonTransformingSerializer`**: only the constructor existed. It now keeps the wrapped serializer and implements `deserialize`, `serialize`, `getDescriptor` and the default transforms. `MapSerializer(k, v)` keeps its serializers too. Fixes `all.mangadex` v1.6.9.
- **Charsets**: `Charset.forName`, `String(bytes, charset)`, `getBytes(charset)`, `InputStreamReader`, `URLEncoder` and `URLDecoder` support GBK, GB18030, Big5, Shift_JIS, EUC-KR and the other WHATWG legacy encodings (new dependency `encoding_rs`). `ResponseBody.string` follows the Content-Type charset, and `asJsoup` / `Jsoup.parse(InputStream)` the page's `<meta>` charset. Fixes `zh.zazhimi`.
- **`HttpUrl.topPrivateDomain`** only removed `www.`; it now returns the registrable domain, or `null` for IP addresses and bare suffixes. It uses a short built-in list of two-level suffixes, not the full public suffix list. Fixes `zh.renta`, together with the missing `SuspendFunction` interface.

### New APIs
- `ULong.toString(radix)`, `Element.id(String)`, `WebSettings.setMixedContentMode`.

### Known gaps
- Sources that run pages in a `WebView` (`zh.bilimanga`, `zh.creativecomic`) are still unsupported.

### Tests
- Added `test/v0216.test.mjs` and fixtures `all.mangadex` v1.6.9, `all.webtoons` v1.6.9, `zh.renta` v1.6.0 and `zh.zazhimi` v1.6.4.
- `test/run.mjs apks` matches regional tags (`zh-Hant`, `zh-Hans`) and reports APKs without a matching source as `SKIP`; it used to pass over them silently.

## v0.2.15

### `suspendCancellableCoroutine` network requests
Extensions rebuilt against the current keiyoushi core wrap `Call.enqueue` in `suspendCancellableCoroutine`, and failed on their first request with `no method intercepted`.
- Added `IntrinsicsKt.intercepted`, `DebugProbesKt.probeCoroutineSuspended` and `CancellableContinuationImpl` (`<init>`, `initCancellability`, `invokeOnCancellation`, `isCancelled`, `resume`, `resumeWith`, `getResult`). Failures rethrow the original exception object; a `null` result is distinct from "not resumed"; `getResult` before any resume throws `IllegalStateException` instead of leaking `COROUTINE_SUSPENDED`.
- Added `Throwable.setStackTrace`, which the new `onFailure` callback calls.
- Added `TimeoutKt.withTimeoutOrNull(Duration)` (no timer: only a non-positive timeout yields `null`) and `CompletableDeferred.join`.

### Fixes to existing behaviour
These also change results for extensions that already worked.
- **JSON defaults**: properties missing from the JSON now get their Kotlin default values. The decoder claimed every property was present, so e.g. an absent `List` with an `emptyList()` default became `null`. `@JsonNames` alternatives are honoured.
- **Float/double literals**: comparisons and native calls now decode literals held as raw register bits. Comparing against a literal always gave "equal", which shifted or lost chapter numbers.
- **jsoup selectors**: `:contains`, `:containsOwn` and `:containsData` now apply where they are written, not to the final match, and ignore case. Selectors such as `span:has(> strong:contains(Author)) a` matched nothing.
- **jsoup text**: `text()` and `ownText()` collapse whitespace like jsoup, and only block elements and `<br>` separate words.
- **Dates**: `LocalDate.parse` uses the formatter's pattern (it assumed `dd/MM/yyyy`), patterns without separators such as `yyyyMMdd` parse, and `ZoneId`s are applied. Zones are fixed offsets for UTC, `+HH:MM` ids and DST-free Asian regions; any other region counts as UTC.
- **WebP**: `BitmapFactory` decodes WebP pixels (new dependency `image-webp`). Only the dimensions were read, so sources that descramble WebP images crashed the VM.
- Emoji in dex strings are no longer garbled; `toSortedMap` and `toSortedSet` sort; `URI.getPath` no longer includes the host and decodes percent-escapes; `Arrays.copyOf` keeps the array's runtime class; `Base64InputStream` decodes its source.

### New APIs
- `Class.getField` / `getMethod`, which the core uses to detect ext-lib 1.7 members. Missing members throw, so sources keep using the 1.6 model.
- `Uuid`, `kotlin.io.encoding.Base64.encode`, iterators for `IntProgression`, `CharRange` and `LongRange`, `ReferenceArraySerializer`, `PairSerializer`, `TripleSerializer`.
- okio `peek`, `indexOf(byte)`, `rangeEquals`, `inputStream`, `read(Buffer, long)`, `Buffer.write(ByteString)`, `ByteString.decodeHex`.
- `LocalTime`, `DayOfWeek`, `LocalDate.atTime`, `ZonedDateTime.minus`, `Instant.fromEpochMilliseconds` / `fromEpochSeconds`, `DateTimeFormatter.ofPattern(String)`.
- `URI.getQuery` / `getFragment`, `Uri.encode(String, String)`, `NumberFormat.getIntegerInstance`, `Locale.getISOLanguages`, `HttpException.getCode`, `UpdateStrategy.values`, `SManga.getInitialized`, `Build.MODEL`, `CookieJar.NO_COOKIES`, `Dns.SYSTEM`, and further `StringsKt`, `CollectionsKt`, `ArraysKt`, `RangesKt` and `MathKt` helpers.

### Known gaps
- Sources that run pages in a `WebView` (`zh.bilimanga`, `zh.bookwalkertw`, `zh.creativecomic`) are still unsupported.

### Tests
- Added `test/v0215.test.mjs`, unit tests for the changes above, and fixtures `zh.komiic` v1.6.11 and `zh.manhuagui` v1.6.2 (rebuilds, named with a SHA-256 prefix), `zh.jisumanhua` v1.6.3, `zh.picacomic` v1.6.15 and `zh.rehanman` v1.6.1.
- `test/run.mjs` passes `defaultUserAgent`, as sources calling `setDesktopUserAgent()` require one.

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
