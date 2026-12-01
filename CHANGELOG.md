# Changelog

All notable changes to `dexvm-wasm` are documented here.
The GitHub Release workflow automatically extracts the matching `## vX.Y.Z` section from this file as the release notes.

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
