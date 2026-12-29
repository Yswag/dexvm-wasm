//! Typed bridge for running mihon (keiyoushi) extension dex files.
//!
//! Usage:
//! ```no_run
//! # use dexvm::keiyoushi::*;
//! let mut ext = Keiyoushi::open("fixtures/tachiyomi-all.akuma-v1.4.10.apk").unwrap();
//! ext.set_http(move |r| HttpResp::ok("<html></html>"));
//! let srcs = ext.sources().unwrap();
//! let pages = ext.popular(&srcs[0], 1).unwrap();
//! ```
//!
//! The bridge follows the classic mihon request/parse contract: build a
//! request with `popularMangaRequest`-style methods, execute it through the
//! registered HTTP callback, then hand the response to the matching
//! `*Parse` method. Host-side defaults (`mangaDetailsRequest` etc.) are
//! implemented as natives on `HttpSource`.

use std::collections::HashMap;
use std::rc::Rc;

use crate::context::{Context, ContextError, SandboxOptions, SettingDefinition, SettingValue};
use crate::manifest::{AppManifest, ManifestError};
use crate::vm::error::JvmError;
use crate::vm::native::keiyoushi::{FILTER_LIST, SCHAPTER, SMANGA};
use crate::vm::object::Native;
use crate::vm::value::JValue;
use crate::vm::Vm;

pub use crate::vm::native::keiyoushi::{CookieStore, HttpData, HttpResp};

/// A live engine: one extension dex plus the host bridge.
pub struct Keiyoushi {
    ctx: Context,
    // wasm: per-source cached JsonElement for direct KeiSource filter fetching
    // (`supportsFilterFetching` / `fetchFilterData()` / `getFilterList(JsonElement?)`).
    filter_data_cache: HashMap<i64, JValue>,
    /// The dialog the host was told about, for `dialog_action`.
    shown_dialog: Option<u32>,
}

/// A source instance (arena id stable for the context lifetime).
#[derive(Debug, Clone, Copy)]
pub struct Source {
    inst: u32,
}

impl Source {
    /// The arena id of the underlying extension source object.
    pub fn inst(&self) -> u32 {
        self.inst
    }
}

#[derive(Debug, Clone, Default)]
pub struct Manga {
    pub title: String,
    pub author: String,
    pub artist: String,
    pub description: String,
    pub genre: String,
    pub status: i32,
    pub thumbnail_url: String,
    pub url: String,
    // wasm: Mihon SManga.update_strategy ("ALWAYS_UPDATE" | "ONLY_FETCH_ONCE").
    pub update_strategy: Option<String>,
    // wasm: ext-lib 1.6 SManga.memo (JSON-encoded JsonObject).
    pub memo: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Chapter {
    pub name: String,
    pub url: String,
    pub date_upload: i64,
    pub scanlator: String,
    // wasm: Mihon SChapter.chapter_number (-1.0 when unset).
    pub chapter_number: f32,
    // wasm: ext-lib 1.6 SChapter.memo (JSON-encoded JsonObject).
    pub memo: Option<String>,
}

impl Default for Chapter {
    fn default() -> Self {
        Self {
            name: String::new(),
            url: String::new(),
            date_upload: 0,
            scanlator: String::new(),
            chapter_number: -1.0,
            memo: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PageRef {
    pub index: i32,
    pub name: String,
    pub url: String,
    pub image_url: String,
}

#[derive(Debug, Clone)]
pub struct MangaPages {
    pub mangas: Vec<Manga>,
    pub has_next: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterKind {
    Plain,
    Header,
    Separator,
    Text,
    Select,
    // wasm: distinguish CheckBox and Sort from Plain.
    CheckBox,
    TriState,
    Group,
    Sort,
}

// wasm: Sort filter Selection(index, ascending).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortState {
    pub index: i32,
    pub ascending: bool,
}

// wasm: typed filter state shared by FilterDef (output) and FilterState (input).
#[derive(Debug, Clone, Default, PartialEq)]
pub enum FilterValue {
    #[default]
    None,
    Index(i32),
    Bool(bool),
    Text(String),
    Sort(Option<SortState>),
    Group(Vec<FilterState>),
}

#[derive(Debug, Clone)]
pub struct FilterDef {
    pub kind: FilterKind,
    pub name: String,
    pub state: FilterValue,
    pub options: Vec<String>,
    // wasm: nested Group children (no longer flattened).
    pub children: Vec<FilterDef>,
}

// wasm: Headless dialog & click outcome models for `clickPreference` / `dialogAction`.
#[derive(Debug, Clone)]
pub struct DialogField {
    pub id: u32,
    pub hint: String,
    pub text: String,
    pub password: bool,
}

#[derive(Debug, Clone)]
pub struct DialogButtonInfo {
    pub which: i32,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct DialogInfo {
    pub id: u32,
    pub title: Option<String>,
    pub message: Option<String>,
    pub fields: Vec<DialogField>,
    pub buttons: Vec<DialogButtonInfo>,
}

#[derive(Debug, Clone)]
pub struct ClickOutcome {
    pub dialog: Option<DialogInfo>,
    pub toasts: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DialogActionOutcome {
    pub dismissed: bool,
    pub dialog: Option<DialogInfo>,
    pub toasts: Vec<String>,
}

impl Keiyoushi {
    /// Collects garbage between operations; `held` are objects the caller keeps.
    pub fn gc_if_large(&mut self, held: &[u32]) {
        let mut held = held.to_vec();
        held.extend(self.shown_dialog);
        for value in self.filter_data_cache.values() {
            if let JValue::Obj(id) = value {
                held.push(*id);
            }
        }
        self.ctx.vm().gc_if_large(&held);
    }

    pub fn new(data: &[u8]) -> Result<Self, ContextError> {
        Ok(Keiyoushi {
            ctx: Context::new_with(data, SandboxOptions::allow_all())?,
            filter_data_cache: HashMap::new(),
            shown_dialog: None,
        })
    }

    /// Borrows the underlying VM context (used by tests and embedders that
    /// need to poke at extension objects or the arena directly).
    pub fn ctx(&mut self) -> &mut Context {
        &mut self.ctx
    }

    /// Loads an extension together with additional DEX/APK libraries that
    /// form its boot classpath. Extension classes take precedence over
    /// library classes.
    pub fn new_with_libraries(data: &[u8], libraries: &[&[u8]]) -> Result<Self, ContextError> {
        Ok(Keiyoushi {
            ctx: Context::new_with_libraries(data, libraries, SandboxOptions::allow_all())?,
            filter_data_cache: HashMap::new(),
            shown_dialog: None,
        })
    }

    pub fn open(path: &str) -> Result<Self, ContextError> {
        let data = std::fs::read(path).map_err(ContextError::Io)?;
        Keiyoushi::new(&data)
    }

    pub fn set_http<F>(&mut self, f: F)
    where
        F: Fn(&HttpData) -> HttpResp + 'static,
    {
        self.ctx.set_http(f);
    }

    pub fn set_http_rc(&mut self, f: Rc<dyn Fn(&HttpData) -> HttpResp>) {
        self.ctx.set_http(move |r| f(r));
    }

    /// Host-owned per-host header resolver (User-Agent + Cookie). The
    /// callback gets the lowercase request host (like
    /// `reqwest::Url::host_str()`); returned values are injected when the
    /// request does not set them itself.
    pub fn set_host_headers<F>(&mut self, f: F)
    where
        F: Fn(&str) -> (Option<String>, Option<String>) + 'static,
    {
        self.ctx.set_host_headers(f);
    }

    // wasm: optional host-supplied default User-Agent (Mihon's defaultUserAgentProvider).
    pub fn set_default_user_agent(&mut self, ua: Option<String>) {
        self.ctx.set_default_user_agent(ua);
    }

    // wasm: execute currently-due detached coroutine jobs queued by GlobalScope.launch /
    // CoroutineScope(...).launch. Returns `(ran, remaining, next_due_ms)`.
    pub fn run_pending(&mut self, max_jobs: Option<usize>) -> (usize, usize, Option<u64>) {
        crate::vm::native::kotlinx::coroutines::run_pending_jobs(self.ctx.vm(), max_jobs)
    }

    /// Selects the host-owned file used to persist Android
    /// `SharedPreferences`. Without this, preferences remain in memory only.
    pub fn set_shared_preferences_path(&mut self, path: impl AsRef<std::path::Path>) {
        self.ctx.set_shared_preferences_path(path);
    }

    /// Returns true if the source implements `ConfigurableSource` or declares
    /// `setupPreferenceScreen` / `createPreferenceScreen` in DEX bytecode.
    // wasm:
    pub fn has_preference_screen(&mut self, src: &Source) -> bool {
        self.is_configurable(src)
            || self.has_dex_method(
                src,
                "setupPreferenceScreen",
                "(Landroidx/preference/PreferenceScreen;)V",
            )
            || self.has_dex_method(
                src,
                "createPreferenceScreen",
                "(Landroid/content/Context;)Landroidx/preference/PreferenceScreen;",
            )
    }

    /// Materializes a fresh AndroidX preference screen for `src` and returns
    /// `(screen_obj_id, definitions)`. Propagates any exception thrown by the
    /// extension instead of swallowing it.
    // wasm:
    pub fn preference_screen(
        &mut self,
        src: &Source,
    ) -> Result<(u32, Vec<SettingDefinition>), JvmError> {
        const CREATE_SIG: &str =
            "(Landroid/content/Context;)Landroidx/preference/PreferenceScreen;";
        if self.has_dex_method(src, "createPreferenceScreen", CREATE_SIG) {
            let ctx_inst = {
                let vm = self.vm();
                let cid = vm.ensure_class_by_desc("Landroid/content/Context;")?;
                vm.alloc_instance(cid)?
            };
            let screen = self.ctx.invoke_on(
                src.inst,
                "createPreferenceScreen",
                CREATE_SIG,
                &[JValue::Obj(ctx_inst)],
            )?;
            let screen_id = screen.as_obj();
            let defs = self.ctx.setting_definitions_for_screen(screen);
            return Ok((screen_id, defs));
        }
        let screen = {
            let vm = self.vm();
            let cid = vm.ensure_class_by_desc("Landroidx/preference/PreferenceScreen;")?;
            vm.arena.alloc(
                cid,
                Vec::new(),
                Some(Native::PreferenceScreen {
                    children: Vec::new(),
                    title: None,
                }),
            )
        };
        self.ctx.invoke_on(
            src.inst,
            "setupPreferenceScreen",
            "(Landroidx/preference/PreferenceScreen;)V",
            &[JValue::Obj(screen)],
        )?;
        Ok((
            screen,
            self.ctx.setting_definitions_for_screen(JValue::Obj(screen)),
        ))
    }

    /// Materializes the source's AndroidX preference screen and returns the
    /// captured definitions. Both mihon-era shapes are supported:
    /// `ConfigurableSource.setupPreferenceScreen(screen)` and, when the
    /// extension declares it, the newer `createPreferenceScreen(context)`.
    /// Needs no network.
    pub fn preference_definitions(
        &mut self,
        src: &Source,
    ) -> Result<Vec<SettingDefinition>, JvmError> {
        Ok(self.preference_screen(src)?.1)
    }

    /// Finds a clickable `Preference` with `key` inside `screen_id` and invokes
    /// its `OnPreferenceClickListener.onPreferenceClick(pref)`, capturing any
    /// shown `AlertDialog` and `Toast`s.
    // wasm:
    pub fn click_preference(
        &mut self,
        screen_id: u32,
        key: &str,
    ) -> Result<ClickOutcome, JvmError> {
        fn find_pref(vm: &Vm, node: JValue, want_key: &str) -> Option<(u32, Option<JValue>)> {
            let JValue::Obj(id) = node else { return None };
            match vm.arena.objects.get(id as usize)?.native.as_ref()? {
                Native::Preference {
                    key, on_click, ..
                } => {
                    let k = key.and_then(|v| vm.str_of_jvalue(v));
                    if k.as_deref() == Some(want_key) {
                        return Some((id, *on_click));
                    }
                    None
                }
                Native::PreferenceScreen { children, .. } => {
                    for &c in children {
                        if let Some(hit) = find_pref(vm, c, want_key) {
                            return Some(hit);
                        }
                    }
                    None
                }
                _ => None,
            }
        }

        let Some((pref_id, listener)) = find_pref(self.ctx.vm(), JValue::Obj(screen_id), key)
        else {
            return Err(JvmError::Resolution(format!(
                "no preference with key \"{key}\""
            )));
        };
        let Some(listener) = listener else {
            return Err(JvmError::Resolution(format!(
                "preference \"{key}\" has no click listener"
            )));
        };

        {
            let vm = self.ctx.vm();
            vm.captured_toasts.clear();
            vm.last_shown_dialog = None;
        }
        let listener_id = listener.as_obj();
        self.ctx.invoke_on(
            listener_id,
            "onPreferenceClick",
            "(Landroidx/preference/Preference;)Z",
            &[JValue::Obj(pref_id)],
        )?;

        let (toasts, dlg_id) = {
            let vm = self.ctx.vm();
            (
                std::mem::take(&mut vm.captured_toasts),
                vm.last_shown_dialog.take(),
            )
        };
        let dialog = dlg_id.and_then(|id| self.read_dialog(id));
        Ok(ClickOutcome { dialog, toasts })
    }

    /// Writes `fields` back into the corresponding `EditText` views of
    /// `dialog_id`, invokes the button `which` (preferring an overridden
    /// `View.OnClickListener` installed in `setOnShowListener`, otherwise the
    /// builder's `DialogInterface.OnClickListener` + auto-dismiss), and returns
    /// whether the dialog was dismissed plus any captured toasts.
    // wasm:
    pub fn dialog_action(
        &mut self,
        dialog_id: u32,
        which: i32,
        fields: &[(u32, String)],
    ) -> Result<DialogActionOutcome, JvmError> {
        let (btn_id, builder_listener, already_dismissed) = match self
            .ctx
            .vm()
            .arena
            .objects
            .get(dialog_id as usize)
            .and_then(|o| o.native.as_ref())
        {
            Some(Native::AlertDialog {
                buttons, dismissed, ..
            }) => {
                let Some((_, _, listener, btn_id)) = buttons.iter().find(|(w, _, _, _)| *w == which)
                else {
                    return Err(JvmError::Resolution(format!(
                        "dialog {dialog_id} has no button with which={which}"
                    )));
                };
                (*btn_id, *listener, *dismissed)
            }
            _ => {
                return Err(JvmError::Resolution(format!(
                    "no dialog with id {dialog_id}"
                )));
            }
        };
        if already_dismissed {
            return Err(JvmError::Resolution(format!(
                "dialog {dialog_id} is already dismissed"
            )));
        }

        // Write host-supplied field values back into the EditText views.
        {
            let vm = self.ctx.vm();
            for (field_id, val) in fields {
                if let Some(Some(Native::EditText { text, .. })) = vm
                    .arena
                    .objects
                    .get_mut(*field_id as usize)
                    .map(|o| o.native.as_mut())
                {
                    *text = val.clone();
                }
            }
            vm.captured_toasts.clear();
        }

        // Check if the extension overrode the Button's View.OnClickListener in onShow.
        let view_listener = match self
            .ctx
            .vm()
            .arena
            .objects
            .get(btn_id as usize)
            .and_then(|o| o.native.as_ref())
        {
            Some(Native::DialogButton { on_click, .. }) => *on_click,
            _ => None,
        };

        if let Some(vl) = view_listener {
            self.ctx.invoke_on(
                vl.as_obj(),
                "onClick",
                "(Landroid/view/View;)V",
                &[JValue::Obj(btn_id)],
            )?;
        } else {
            if let Some(bl) = builder_listener {
                self.ctx.invoke_on(
                    bl.as_obj(),
                    "onClick",
                    "(Landroid/content/DialogInterface;I)V",
                    &[JValue::Obj(dialog_id), JValue::Int(which)],
                )?;
            }
            if let Some(Some(Native::AlertDialog { dismissed, .. })) = self
                .ctx
                .vm()
                .arena
                .objects
                .get_mut(dialog_id as usize)
                .map(|o| o.native.as_mut())
            {
                *dismissed = true;
            }
        }

        let toasts = std::mem::take(&mut self.ctx.vm().captured_toasts);
        let dismissed = matches!(
            self.ctx
                .vm()
                .arena
                .objects
                .get(dialog_id as usize)
                .and_then(|o| o.native.as_ref()),
            Some(Native::AlertDialog {
                dismissed: true,
                ..
            })
        );
        let dialog = if dismissed {
            None
        } else {
            self.read_dialog(dialog_id)
        };
        Ok(DialogActionOutcome {
            dismissed,
            dialog,
            toasts,
        })
    }

    fn read_dialog(&mut self, dialog_id: u32) -> Option<DialogInfo> {
        self.shown_dialog = Some(dialog_id);
        fn is_password_input_type(input_type: i32) -> bool {
            let cls = input_type & 0x0f;
            let var = input_type & 0x0ff0;
            (cls == 1 && matches!(var, 0x80 | 0x90 | 0xe0)) || (cls == 2 && var == 0x10)
        }
        fn collect_fields(vm: &Vm, view: JValue, out: &mut Vec<DialogField>) {
            let JValue::Obj(id) = view else { return };
            let Some(native) = vm.arena.objects.get(id as usize).and_then(|o| o.native.as_ref())
            else {
                return;
            };
            match native {
                Native::EditText {
                    text,
                    hint,
                    input_type,
                    ..
                } => out.push(DialogField {
                    id,
                    hint: hint.clone(),
                    text: text.clone(),
                    password: is_password_input_type(*input_type),
                }),
                Native::ViewGroup { children } => {
                    for &c in children {
                        collect_fields(vm, c, out);
                    }
                }
                _ => {}
            }
        }

        let vm = self.ctx.vm();
        let Some(Native::AlertDialog {
            title,
            message,
            view,
            buttons,
            dismissed,
            ..
        }) = vm
            .arena
            .objects
            .get(dialog_id as usize)
            .and_then(|o| o.native.as_ref())
        else {
            return None;
        };
        if *dismissed {
            return None;
        }
        let mut fields = Vec::new();
        if let Some(v) = *view {
            collect_fields(vm, v, &mut fields);
        }
        let buttons = buttons
            .iter()
            .map(|(which, text, _, _)| DialogButtonInfo {
                which: *which,
                text: text.clone(),
            })
            .collect();
        Some(DialogInfo {
            id: dialog_id,
            title: title.clone(),
            message: message.clone(),
            fields,
            buttons,
        })
    }

    pub fn get_all_setting_definitions(&self) -> Vec<SettingDefinition> {
        self.ctx.get_all_setting_definitions()
    }

    /// Resolves an arena object to its string payload, if it is one
    /// (e.g. the `default_value` of a [`SettingDefinition`]).
    pub fn string_of(&mut self, id: u32) -> Option<String> {
        self.ctx.string_of(id)
    }

    /// Parsed `AndroidManifest.xml` metadata of the extension APK:
    /// package id, app name, icon resource id and sdk levels.
    pub fn manifest(&mut self) -> Result<AppManifest, ManifestError> {
        self.ctx.manifest()
    }

    /// The extension's launcher icon (`android:icon`) as decoded PNG bytes.
    pub fn app_icon(&mut self) -> Option<Vec<u8>> {
        self.ctx.icon_bytes()
    }

    pub fn get_settings(
        &mut self,
        preference_file: &str,
    ) -> std::collections::HashMap<String, SettingValue> {
        self.ctx.get_settings(preference_file)
    }

    /// The names of the `SharedPreferences` files the extension has
    /// requested so far; settings must be persisted under these names.
    pub fn preference_file_names(&self) -> Vec<String> {
        self.ctx.preference_file_names()
    }

    pub fn on_update_settings<F>(&mut self, callback: F)
    where
        F: Fn(&str, &SettingValue) + 'static,
    {
        self.ctx.on_update_settings(callback);
    }

    pub fn update_setting(
        &mut self,
        preference_file: &str,
        key: &str,
        value: SettingValue,
    ) -> std::io::Result<()> {
        self.ctx.update_setting(preference_file, key, value)
    }

    /// Replaces the in-memory values of one `SharedPreferences` file with
    /// the host's stored settings. No disk I/O happens and the host
    /// callback is not notified, so this is safe to call at engine startup
    /// (e.g. when seeding RakuYomi's `settings.source_settings` into a
    /// freshly created engine before the extension reads them).
    pub fn seed_preferences(
        &mut self,
        preference_file: &str,
        values: &HashMap<String, SettingValue>,
    ) {
        self.ctx.seed_preferences(preference_file, values)
    }

    fn vm(&mut self) -> &mut Vm {
        self.ctx.vm()
    }

    /// Instantiates the extension's sources. Two shapes are supported,
    /// matching what mihon ships across extension generations:
    /// - modern factories: a class declaring `createSources()` (returning a
    ///   list, one source per bundled site variation);
    /// - legacy single-source apks where `ExtensionGenerated` inherits from
    ///   `HttpSource`/`Source` directly.
    pub fn sources(&mut self) -> Result<Vec<Source>, JvmError> {
        let factory = self.vm().find_factory_class("createSources");
        if let Ok(desc) = factory {
            match self.sources_from_factory(&desc) {
                Ok(out) if !out.is_empty() => return Ok(out),
                Ok(_) => {}
                Err(e) => log::warn!(
                    "wasm: createSources failed ({e}); falling back to single-source discovery"
                ),
            }
        }
        let desc = self.vm().find_http_source_subclass()?;
        self.ctx.call(&desc, "<init>", &[])?;
        let inst = self
            .ctx
            .last_instance()
            .ok_or_else(|| JvmError::Resolution(format!("{desc}: no instance after <init>")))?;
        Ok(vec![Source { inst }])
    }

    /// One factory failure must not hide sources that still work: the caller
    /// falls back to the legacy single-source path when this errors.
    fn sources_from_factory(&mut self, desc: &str) -> Result<Vec<Source>, JvmError> {
        self.ctx.call(desc, "<init>", &[])?;
        let list = self.ctx.invoke("createSources", &[])?;
        let items = match list {
            JValue::Obj(id) => match &self.vm().arena.objects[id as usize].native {
                Some(Native::List(items)) => items.clone(),
                _ => return Err(JvmError::Resolution("createSources: bad result".into())),
            },
            _ => return Err(JvmError::Resolution("createSources: bad result".into())),
        };
        let mut out = Vec::new();
        for item in items {
            if let JValue::Obj(o) = item {
                out.push(Source { inst: o });
            }
        }
        Ok(out)
    }

    pub fn source_name(&mut self, src: &Source) -> Result<String, JvmError> {
        self.call_str(src, "getName", "()Ljava/lang/String;", &[])
    }

    pub fn source_lang(&mut self, src: &Source) -> Result<String, JvmError> {
        self.call_str(src, "getLang", "()Ljava/lang/String;", &[])
    }

    pub fn source_id(&mut self, src: &Source) -> Result<i64, JvmError> {
        let v = self.ctx.invoke_on(src.inst, "getId", "()J", &[])?;
        match v {
            JValue::Long(l) => Ok(l),
            JValue::Int(i) => Ok(i64::from(i)),
            other => Err(JvmError::Resolution(format!("getId returned {other:?}"))),
        }
    }

    /// The `SharedPreferences` file name the source reads its settings
    /// from: mihon's `preferenceKey() = "source_<id>"`. Settings must be
    /// persisted under this name for the extension to see them.
    pub fn preference_file(&mut self, src: &Source) -> Result<String, JvmError> {
        Ok(format!("source_{}", self.source_id(src)?))
    }

    pub fn supports_latest(&mut self, src: &Source) -> Result<bool, JvmError> {
        let v = self
            .ctx
            .invoke_on(src.inst, "getSupportsLatest", "()Z", &[])?;
        Ok(!v.is_zero())
    }

    /// Returns true iff the source instance implements
    /// `eu.kanade.tachiyomi.source.ConfigurableSource` (matches Mihon's
    /// `source is ConfigurableSource` without running `setupPreferenceScreen`).
    // wasm:
    pub fn is_configurable(&mut self, src: &Source) -> bool {
        let vm = self.ctx.vm();
        let Some(obj_class) = vm.arena.objects.get(src.inst as usize).map(|o| o.class) else {
            return false;
        };
        let Ok(target) = vm.ensure_class_by_desc("Leu/kanade/tachiyomi/source/ConfigurableSource;")
        else {
            return false;
        };
        vm.is_assignable(obj_class, target).unwrap_or(false)
    }

    // wasm: true iff the source implements `ResolvableSource` (ext-lib 1.5+).
    pub fn is_resolvable(&mut self, src: &Source) -> bool {
        let vm = self.ctx.vm();
        let Some(obj_class) = vm.arena.objects.get(src.inst as usize).map(|o| o.class) else {
            return false;
        };
        let Ok(target) =
            vm.ensure_class_by_desc("Leu/kanade/tachiyomi/source/online/ResolvableSource;")
        else {
            return false;
        };
        vm.is_assignable(obj_class, target).unwrap_or(false)
    }

    // wasm: HttpSource.getHomeUrl() (ext-lib 1.6), falling back to getBaseUrl().
    pub fn home_url(&mut self, src: &Source) -> Result<String, JvmError> {
        let v = self
            .ctx
            .invoke_on(src.inst, "getHomeUrl", "()Ljava/lang/String;", &[])
            .or_else(|_| self.ctx.invoke_on(src.inst, "getBaseUrl", "()Ljava/lang/String;", &[]))?;
        Ok(self.ctx.vm().str_of_jvalue(v).unwrap_or_default())
    }

    // wasm: HttpSource.getMangaUrl(SManga) (ext-lib 1.4+).
    pub fn manga_url(&mut self, src: &Source, manga: &Manga) -> Result<String, JvmError> {
        let sm = self.alloc_manga(manga)?;
        let v = self.ctx.invoke_on(
            src.inst,
            "getMangaUrl",
            "(Leu/kanade/tachiyomi/source/model/SManga;)Ljava/lang/String;",
            &[sm],
        )?;
        Ok(self.ctx.vm().str_of_jvalue(v).unwrap_or_default())
    }

    // wasm: HttpSource.getChapterUrl(SChapter) (ext-lib 1.4+).
    pub fn chapter_url(&mut self, src: &Source, chapter: &Chapter) -> Result<String, JvmError> {
        let sc = self.alloc_chapter(chapter)?;
        let v = self.ctx.invoke_on(
            src.inst,
            "getChapterUrl",
            "(Leu/kanade/tachiyomi/source/model/SChapter;)Ljava/lang/String;",
            &[sc],
        )?;
        Ok(self.ctx.vm().str_of_jvalue(v).unwrap_or_default())
    }

    // wasm: ResolvableSource.getUriType(String) -> "manga" | "chapter" | "unknown".
    pub fn uri_type(&mut self, src: &Source, uri: &str) -> Result<String, JvmError> {
        let uri_obj = self.ctx.vm().alloc_string(uri);
        let v = self.ctx.invoke_on(
            src.inst,
            "getUriType",
            "(Ljava/lang/String;)Leu/kanade/tachiyomi/source/online/UriType;",
            &[uri_obj],
        )?;
        let desc = match v {
            JValue::Obj(o) => {
                let vm = self.ctx.vm();
                vm.arena
                    .objects
                    .get(o as usize)
                    .map(|obj| vm.str_of(vm.classes[obj.class as usize].descriptor).to_string())
                    .unwrap_or_default()
            }
            _ => String::new(),
        };
        Ok(match desc.as_str() {
            "Leu/kanade/tachiyomi/source/online/UriType$Manga;" => "manga".into(),
            "Leu/kanade/tachiyomi/source/online/UriType$Chapter;" => "chapter".into(),
            _ => "unknown".into(),
        })
    }

    // wasm: ResolvableSource.getManga(String) -> Option<Manga>.
    pub fn resolve_manga(&mut self, src: &Source, uri: &str) -> Result<Option<Manga>, JvmError> {
        let uri_obj = self.ctx.vm().alloc_string(uri);
        let cont = self.suspend_cont()?;
        let v = self.ctx.invoke_on(
            src.inst,
            "getManga",
            "(Ljava/lang/String;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
            &[uri_obj, cont],
        )?;
        if v.is_null_ref() {
            return Ok(None);
        }
        self.read_manga(v)
    }

    // wasm: ResolvableSource.getChapter(String) -> Option<Chapter>.
    pub fn resolve_chapter(&mut self, src: &Source, uri: &str) -> Result<Option<Chapter>, JvmError> {
        let uri_obj = self.ctx.vm().alloc_string(uri);
        let cont = self.suspend_cont()?;
        let v = self.ctx.invoke_on(
            src.inst,
            "getChapter",
            "(Ljava/lang/String;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
            &[uri_obj, cont],
        )?;
        if v.is_null_ref() {
            return Ok(None);
        }
        Ok(self.read_chapter(v))
    }

    pub fn popular(&mut self, src: &Source, page: i32) -> Result<MangaPages, JvmError> {
        const FETCH_SIG: &str = "(I)Lrx/Observable;";
        if self.has_dex_method(src, "fetchPopularManga", FETCH_SIG) {
            if let Some(mangas) = self.try_fetch_observable(
                src,
                "fetchPopularManga",
                FETCH_SIG,
                &[JValue::Int(page)],
            )? {
                return self.manga_pages(mangas);
            }
        }
        let req = self.ctx.invoke_on(
            src.inst,
            "popularMangaRequest",
            "(I)Lokhttp3/Request;",
            &[JValue::Int(page)],
        )?;
        let resp = self.execute(req)?;
        let mangas = self.ctx.invoke_on(
            src.inst,
            "popularMangaParse",
            "(Lokhttp3/Response;)Leu/kanade/tachiyomi/source/model/MangasPage;",
            &[resp],
        )?;
        self.manga_pages(mangas)
    }

    pub fn latest(&mut self, src: &Source, page: i32) -> Result<MangaPages, JvmError> {
        const FETCH_SIG: &str = "(I)Lrx/Observable;";
        if self.has_dex_method(src, "fetchLatestUpdates", FETCH_SIG) {
            if let Some(mangas) = self.try_fetch_observable(
                src,
                "fetchLatestUpdates",
                FETCH_SIG,
                &[JValue::Int(page)],
            )? {
                return self.manga_pages(mangas);
            }
        }
        let req = self.ctx.invoke_on(
            src.inst,
            "latestUpdatesRequest",
            "(I)Lokhttp3/Request;",
            &[JValue::Int(page)],
        )?;
        let resp = self.execute(req)?;
        let mangas = self.ctx.invoke_on(
            src.inst,
            "latestUpdatesParse",
            "(Lokhttp3/Response;)Leu/kanade/tachiyomi/source/model/MangasPage;",
            &[resp],
        )?;
        self.manga_pages(mangas)
    }

    /// Executes a search: builds the request from the query plus the given
    /// filter states and parses the result.
    pub fn search(
        &mut self,
        src: &Source,
        page: i32,
        query: &str,
        filters: &[FilterState],
    ) -> Result<MangaPages, JvmError> {
        let flist = self.build_filter_list(src, filters)?;
        let query_obj = self.ctx.vm().alloc_string(query);

        // Rx-style override (M+): fetchSearchManga emits the MangasPage
        // directly and the request/parse pair below is a stub.
        const FETCH_SIG: &str =
            "(ILjava/lang/String;Leu/kanade/tachiyomi/source/model/FilterList;)Lrx/Observable;";
        if self.has_dex_method(src, "fetchSearchManga", FETCH_SIG) {
            if let Some(mangas) = self.try_fetch_observable(
                src,
                "fetchSearchManga",
                FETCH_SIG,
                &[JValue::Int(page), query_obj, flist],
            )? {
                return self.manga_pages(mangas);
            }
        }

        let req = self.ctx.invoke_on(
            src.inst,
            "searchMangaRequest",
            "(ILjava/lang/String;Leu/kanade/tachiyomi/source/model/FilterList;)Lokhttp3/Request;",
            &[JValue::Int(page), query_obj, flist],
        )?;
        let resp = self.execute(req)?;
        let mangas = self.ctx.invoke_on(
            src.inst,
            "searchMangaParse",
            "(Lokhttp3/Response;)Leu/kanade/tachiyomi/source/model/MangasPage;",
            &[resp],
        )?;
        self.manga_pages(mangas)
    }

    /// Tries the RxJava-style `fetch*` override for a source operation.
    ///
    /// Old-style sources (M+) override `fetchSearchManga` & friends and leave
    /// the request/parse pair as deliberate
    /// `throw UnsupportedOperationException` stubs; coroutine-era sources
    /// inherit the Rx default which delegates back to those same hooks. This
    /// helper runs the override when present and unwraps the synchronously
    /// evaluated Observable:
    /// - missing method / inner `UnsupportedOperationException` → `Ok(None)`
    ///   (caller falls back to the request+parse path),
    /// - success → `Ok(Some(value))` (the single emitted item).
    fn try_fetch_observable(
        &mut self,
        src: &Source,
        method: &str,
        sig: &str,
        args: &[JValue],
    ) -> Result<Option<JValue>, JvmError> {
        use crate::vm::object::Native;

        let ob = match self.ctx.invoke_on(src.inst, method, sig, args) {
            Ok(v) => v,
            Err(JvmError::Resolution(_)) => return Ok(None),
            Err(e) => return Err(e),
        };

        let (values, error) = match self
            .ctx
            .vm()
            .payload_of(ob)
        {
            Some(Native::RxObservable { values, error, .. }) => (values.clone(), error),
            _ => return Ok(None),
        };

        if let JValue::Obj(err_id) = error {
            let class = {
                let vm = self.ctx.vm();
                vm.arena
                    .objects
                    .get(err_id as usize)
                    .map(|o| o.class)
                    .unwrap_or(0)
            };
            let class_desc = {
                let vm = self.ctx.vm();
                vm.class_desc_str(class)
            };
            if class_desc == "Ljava/lang/UnsupportedOperationException;" {
                return Ok(None);
            }
            return Err(JvmError::Uncaught(err_id));
        }

        Ok(values.into_iter().next())
    }

    // wasm: returns true iff virtual dispatch on `src` resolves to a DEX bytecode
    // method rather than a host native stub (or missing method).
    pub fn has_dex_method(&mut self, src: &Source, name: &str, sig: &str) -> bool {
        use crate::dex::insn::InvokeKind;
        use crate::vm::{MethodRef, Target};
        let vm = self.ctx.vm();
        let mref = MethodRef {
            name: vm.intern(name),
            sig: vm.intern(sig),
            ret: 0,
            args: Vec::new(),
            class_desc: 0,
        };
        matches!(
            vm.resolve_target(InvokeKind::Virtual, &mref, Some(src.inst), 0),
            Ok(target) if !matches!(target, Target::Native(_))
        )
    }

    // wasm: true when the source implements ext-lib 1.6 `getMangaUpdate` / `fetchMangaUpdate`.
    pub fn has_manga_update(&mut self, src: &Source) -> bool {
        const SIG: &str =
            "(Leu/kanade/tachiyomi/source/model/SManga;Ljava/util/List;ZZLkotlin/coroutines/Continuation;)Ljava/lang/Object;";
        self.has_dex_method(src, "getMangaUpdate", SIG)
            || self.has_dex_method(src, "fetchMangaUpdate", SIG)
    }

    // wasm: true when the source implements suspend `getPopularManga` in DEX bytecode.
    pub fn has_get_popular(&mut self, src: &Source) -> bool {
        self.has_dex_method(
            src,
            "getPopularManga",
            "(ILkotlin/coroutines/Continuation;)Ljava/lang/Object;",
        )
    }

    // wasm: true when the source implements suspend `getLatestUpdates` in DEX bytecode.
    pub fn has_get_latest(&mut self, src: &Source) -> bool {
        self.has_dex_method(
            src,
            "getLatestUpdates",
            "(ILkotlin/coroutines/Continuation;)Ljava/lang/Object;",
        )
    }

    // wasm: true when the source implements suspend `getSearchManga` in DEX bytecode.
    pub fn has_get_search(&mut self, src: &Source) -> bool {
        self.has_dex_method(
            src,
            "getSearchManga",
            "(ILjava/lang/String;Leu/kanade/tachiyomi/source/model/FilterList;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
        )
    }

    // wasm: true when the source implements suspend `getPageList` in DEX bytecode.
    pub fn has_get_pages(&mut self, src: &Source) -> bool {
        self.has_dex_method(
            src,
            "getPageList",
            "(Leu/kanade/tachiyomi/source/model/SChapter;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
        )
    }

    pub fn manga_details(&mut self, src: &Source, manga: &Manga) -> Result<Manga, JvmError> {
        let m = self.alloc_manga(manga)?;
        // wasm: only invoke `fetchMangaDetails` when the extension actually overrides
        // it in DEX bytecode; otherwise the HttpSource native stub would execute an
        // HTTP request and fail on stub `mangaDetailsParse`, causing a duplicate request.
        const FETCH_SIG: &str = "(Leu/kanade/tachiyomi/source/model/SManga;)Lrx/Observable;";
        if self.has_dex_method(src, "fetchMangaDetails", FETCH_SIG) {
            if let Some(out) =
                self.try_fetch_observable(src, "fetchMangaDetails", FETCH_SIG, &[m])?
            {
                return self
                    .read_manga(out)?
                    .ok_or_else(|| JvmError::Resolution("fetchMangaDetails: not a SManga".into()));
            }
        }

        let req = self.ctx.invoke_on(
            src.inst,
            "mangaDetailsRequest",
            "(Leu/kanade/tachiyomi/source/model/SManga;)Lokhttp3/Request;",
            &[m],
        )?;
        let resp = self.execute(req)?;
        let out = self.ctx.invoke_on(
            src.inst,
            "mangaDetailsParse",
            "(Lokhttp3/Response;)Leu/kanade/tachiyomi/source/model/SManga;",
            &[resp],
        )?;
        self.read_manga(out)?
            .ok_or_else(|| JvmError::Resolution("mangaDetailsParse: not a SManga".into()))
    }

    pub fn chapters(&mut self, src: &Source, manga: &Manga) -> Result<Vec<Chapter>, JvmError> {
        let m = self.alloc_manga(manga)?;
        const FETCH_SIG: &str = "(Leu/kanade/tachiyomi/source/model/SManga;)Lrx/Observable;";
        if self.has_dex_method(src, "fetchChapterList", FETCH_SIG) {
            if let Some(list) =
                self.try_fetch_observable(src, "fetchChapterList", FETCH_SIG, &[m])?
            {
                return self.read_chapter_list(list);
            }
        }

        let req = self.ctx.invoke_on(
            src.inst,
            "chapterListRequest",
            "(Leu/kanade/tachiyomi/source/model/SManga;)Lokhttp3/Request;",
            &[m],
        )?;
        let resp = self.execute(req)?;
        let list = self.ctx.invoke_on(
            src.inst,
            "chapterListParse",
            "(Lokhttp3/Response;)Ljava/util/List;",
            &[resp],
        )?;
        self.read_chapter_list(list)
    }

    pub fn pages(&mut self, src: &Source, chapter: &Chapter) -> Result<Vec<PageRef>, JvmError> {
        let c = self.alloc_chapter(chapter)?;
        const FETCH_SIG: &str = "(Leu/kanade/tachiyomi/source/model/SChapter;)Lrx/Observable;";
        if self.has_dex_method(src, "fetchPageList", FETCH_SIG) {
            if let Some(list) =
                self.try_fetch_observable(src, "fetchPageList", FETCH_SIG, &[c])?
            {
                return self.read_page_list(list);
            }
        }

        let req = self.ctx.invoke_on(
            src.inst,
            "pageListRequest",
            "(Leu/kanade/tachiyomi/source/model/SChapter;)Lokhttp3/Request;",
            &[c],
        )?;
        let resp = self.execute(req)?;
        let list = self.ctx.invoke_on(
            src.inst,
            "pageListParse",
            "(Lokhttp3/Response;)Ljava/util/List;",
            &[resp],
        )?;
        self.read_page_list(list)
    }

    pub fn filters(&mut self, src: &Source) -> Result<Vec<FilterDef>, JvmError> {
        let flist = self.obtain_filter_list(src)?;
        self.read_filters(flist)
    }

    /// Obtains the extension's `FilterList` following both the classic
    /// `HttpSource.getFilterList()` and the `KeiSource` filter-fetching flow:
    /// - When 0-arg `getFilterList()` is in DEX (including R8-minified
    ///   `KeiSource` extensions), invokes it; if it returns a `FilterList` and
    ///   spawns a background filter-fetch job (`GlobalScope.launch` ->
    ///   `fetchFilterData()` + `writeFilterCache()`), executes that job inline
    ///   and re-invokes `getFilterList()` so the populated filters are returned
    ///   immediately and cached in the VM's cache dir for the lifetime of the
    ///   handle.
    /// - When only the 1-arg `getFilterList(JsonElement?)` is in DEX
    ///   (unminified / direct `KeiSource` subclasses), checks
    ///   `getSupportsFilterFetching()Z`, runs suspend `fetchFilterData()` once
    ///   per source (cached in `filter_data_cache`), and passes the resulting
    ///   `JsonElement` (or `null` when disabled / failed) to
    ///   `getFilterList(JsonElement?)`.
    // wasm:
    fn obtain_filter_list(&mut self, src: &Source) -> Result<JValue, JvmError> {
        const GET_FILTER_LIST_0: &str = "()Leu/kanade/tachiyomi/source/model/FilterList;";
        const GET_FILTER_LIST_1: &str =
            "(Lkotlinx/serialization/json/JsonElement;)Leu/kanade/tachiyomi/source/model/FilterList;";
        const SUPPORTS_FETCH: &str = "()Z";
        const FETCH_FILTER_DATA: &str = "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;";

        if !self.has_dex_method(src, "getFilterList", GET_FILTER_LIST_0)
            && self.has_dex_method(src, "getFilterList", GET_FILTER_LIST_1)
        {
            let supports = if self.has_dex_method(src, "getSupportsFilterFetching", SUPPORTS_FETCH) {
                match self
                    .ctx
                    .invoke_on(src.inst, "getSupportsFilterFetching", SUPPORTS_FETCH, &[])
                {
                    Ok(v) => v.as_int() != 0,
                    Err(_) => false,
                }
            } else {
                false
            };

            let data = if supports {
                let sid = self.source_id(src).unwrap_or(-1);
                if let Some(&cached) = self.filter_data_cache.get(&sid) {
                    cached
                } else {
                    match self.suspend_cont().and_then(|cont| {
                        self.ctx.invoke_on(
                            src.inst,
                            "fetchFilterData",
                            FETCH_FILTER_DATA,
                            &[cont],
                        )
                    }) {
                        Ok(val) => {
                            self.filter_data_cache.insert(sid, val);
                            val
                        }
                        Err(e) => {
                            let desc = self.describe_error(&e);
                            log::warn!("dexvm fetchFilterData failed: {desc}");
                            JValue::Null
                        }
                    }
                }
            } else {
                JValue::Null
            };

            return self
                .ctx
                .invoke_on(src.inst, "getFilterList", GET_FILTER_LIST_1, &[data]);
        }

        let (pending_before, cache_reads_before, fs_writes_before) = {
            let vm = self.ctx.vm();
            (vm.pending_jobs.len(), vm.cache_dir_reads, vm.fs_writes)
        };
        let flist = self
            .ctx
            .invoke_on(src.inst, "getFilterList", GET_FILTER_LIST_0, &[])?;

        let is_filter_list = matches!(self.ctx.vm().payload_of(flist), Some(Native::SFilterList(_)));
        let spawned = self.ctx.vm().pending_jobs.len() > pending_before;
        if is_filter_list && spawned {
            let cache_touched = self.ctx.vm().cache_dir_reads > cache_reads_before;
            let (ran, all_ok) =
                crate::vm::native::kotlinx::coroutines::run_pending_jobs_from(
                    self.ctx.vm(),
                    pending_before,
                );
            if ran > 0 {
                let wrote_cache = self.ctx.vm().fs_writes > fs_writes_before;
                if wrote_cache || (!cache_touched && all_ok) {
                    return self.ctx.invoke_on(
                        src.inst,
                        "getFilterList",
                        GET_FILTER_LIST_0,
                        &[],
                    );
                }
            }
        }
        Ok(flist)
    }
}

/// Per-filter state used when building a [`Keiyoushi::search`] call.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FilterState {
    pub name: String,
    pub state: FilterValue,
}

impl Keiyoushi {
    /// Executes a request through the registered HTTP callback.
    fn execute(&mut self, req: JValue) -> Result<JValue, JvmError> {
        let vm = self.ctx.vm();
        let key = (
            vm.intern("Leu/kanade/tachiyomi/network/RequestsKt;"),
            vm.intern("__host_execute"),
            vm.intern("(Lokhttp3/Request;)Lokhttp3/Response;"),
        );
        let f = *vm.natives.get(&key).ok_or_else(|| {
            JvmError::Resolution("keiyoushi bridge: __host_execute not registered".into())
        })?;
        match f(vm, &[req]) {
            Ok(v) => Ok(v),
            Err(crate::vm::NatErr::Throw(ex)) => Err(JvmError::Uncaught(ex)),
            Err(crate::vm::NatErr::Fatal(e)) => Err(e),
        }
    }

    /// Human-readable description of an error: for `Uncaught` includes the
    /// exception class and message from the VM heap.
    pub fn describe_error(&mut self, e: &JvmError) -> String {
        match e {
            JvmError::Uncaught(id) => {
                let vm = self.ctx.vm();
                let class = vm
                    .arena
                    .objects
                    .get(*id as usize)
                    .map(|o| vm.class_desc_str(o.class))
                    .unwrap_or_default();
                let msg = vm
                    .payload_of(JValue::Obj(*id))
                    .and_then(|p| match p {
                        crate::vm::object::Native::Throwable { message, .. } => message.clone(),
                        _ => None,
                    })
                    .unwrap_or_default();
                format!("uncaught {class}: {msg}")
            }
            other => other.to_string(),
        }
    }

    /// Consumes and returns the formatted Java stack trace for the most recent
    /// uncaught exception, if any.
    pub fn take_java_stack(&mut self) -> Option<String> {
        self.ctx.vm().take_java_stack()
    }

    fn call_str(
        &mut self,
        src: &Source,
        method: &str,
        sig: &str,
        args: &[JValue],
    ) -> Result<String, JvmError> {
        let v = self.ctx.invoke_on(src.inst, method, sig, args)?;
        self.ctx
            .vm()
            .str_of_jvalue(v)
            .ok_or_else(|| JvmError::Resolution(format!("{method}: not a String")))
    }

    fn manga_pages(&mut self, v: JValue) -> Result<MangaPages, JvmError> {
        let (mangas, has_next) = match self.ctx.vm().payload_of(v) {
            Some(Native::SMangasPage { mangas, has_next }) => (mangas, has_next),
            _ => return Err(JvmError::Resolution("not a MangasPage".into())),
        };
        let mut out = Vec::with_capacity(mangas.len());
        for (i, m) in mangas.iter().enumerate() {
            let desc = if let JValue::Obj(o) = m {
                let vm = self.ctx.vm();
                let class = vm.arena.objects[*o as usize].class;
                vm.class_desc_str(class)
            } else {
                format!("{m:?}")
            };
            if std::env::var("DEXVM_TRACE").is_ok() {
                eprintln!("DEXTRACE manga[{i}] = {m:?} class={desc}");
            }
            #[allow(clippy::manual_let_else)]
            let value = match m {
                JValue::Obj(_) => *m,
                _ => continue,
            };
            if let Some(manga) = self.read_manga(value)? {
                out.push(manga);
            }
        }
        Ok(MangaPages {
            mangas: out,
            has_next,
        })
    }

    // wasm: serialize SManga/SChapter memo JsonObject to a JSON string.
    fn read_memo(&mut self, v: JValue) -> Option<String> {
        if v.is_null_ref() {
            return None;
        }
        match self.ctx.vm().payload_of(v) {
            Some(Native::Json(ref jv @ crate::vm::object::JsonVal::Object(ref entries)))
                if !entries.is_empty() =>
            {
                Some(crate::vm::native::serialization::jsonval_to_json(jv))
            }
            _ => None,
        }
    }

    // wasm: parse a JSON-encoded memo string back into a kotlinx JsonObject.
    fn alloc_memo(&mut self, memo: Option<&str>) -> Result<JValue, JvmError> {
        let Some(raw) = memo.filter(|s| !s.is_empty()) else {
            return Ok(JValue::Null);
        };
        let Ok(jv @ crate::vm::object::JsonVal::Object(_)) =
            crate::vm::native::serialization::parse_json(raw)
        else {
            return Ok(JValue::Null);
        };
        let cid = self
            .ctx
            .vm()
            .ensure_class_by_desc("Lkotlinx/serialization/json/JsonObject;")?;
        Ok(JValue::Obj(self.ctx.vm().arena.alloc(
            cid,
            Vec::new(),
            Some(Native::Json(jv)),
        )))
    }

    fn read_manga(&mut self, v: JValue) -> Result<Option<Manga>, JvmError> {
        match self.ctx.vm().payload_of(v) {
            Some(Native::SManga {
                title,
                author,
                artist,
                description,
                genre,
                status,
                thumbnail_url,
                url,
                update_strategy,
                memo,
                ..
            }) => {
                let update_strategy = match self.ctx.vm().payload_of(update_strategy) {
                    Some(Native::Enum { name, .. }) => Some(name),
                    _ => None,
                };
                let memo = self.read_memo(memo);
                Ok(Some(Manga {
                    title,
                    author: author.unwrap_or_default(),
                    artist: artist.unwrap_or_default(),
                    description: description.unwrap_or_default(),
                    genre: genre.unwrap_or_default(),
                    status,
                    thumbnail_url,
                    url,
                    update_strategy,
                    memo,
                }))
            }
            _ => Ok(None),
        }
    }

    fn read_chapter(&mut self, c: JValue) -> Option<Chapter> {
        if let Some(Native::SChapter {
            name,
            url,
            date_upload,
            scanlator,
            chapter_number,
            memo,
        }) = self.ctx.vm().payload_of(c)
        {
            let memo = self.read_memo(memo);
            Some(Chapter {
                name,
                url,
                date_upload,
                scanlator,
                chapter_number,
                memo,
            })
        } else {
            None
        }
    }

    fn read_chapter_list(&mut self, list: JValue) -> Result<Vec<Chapter>, JvmError> {
        let items = match self.ctx.vm().payload_of(list) {
            Some(Native::List(items)) => items,
            _ => {
                if std::env::var("DEXVM_TRACE").is_ok() {
                    let class = match list {
                        JValue::Obj(o) => {
                            let c = self.ctx.vm().arena.objects[o as usize].class;
                            self.ctx.vm().class_desc_str(c).to_string()
                        }
                        _ => "-".to_string(),
                    };
                    eprintln!(
                        "DEXVM_TRACE read_chapter_list: not a List (value={list:?}, class={class}, native={})",
                        match self.ctx.vm().payload_of(list) {
                            Some(Native::Json(_)) => "Json",
                            Some(Native::Str(_)) => "Str",
                            Some(Native::Opaque) => "Opaque",
                            Some(_) => "other",
                            None => "none",
                        }
                    );
                }
                return Err(JvmError::Resolution("not a List".into()));
            }
        };
        let mut out = Vec::with_capacity(items.len());
        for c in items {
            if let Some(ch) = self.read_chapter(c) {
                out.push(ch);
            }
        }
        Ok(out)
    }

    fn read_page_list(&mut self, list: JValue) -> Result<Vec<PageRef>, JvmError> {
        let items = match self.ctx.vm().payload_of(list) {
            Some(Native::List(items)) => items,
            _ => {
                if std::env::var("DEXVM_TRACE").is_ok() {
                    eprintln!(
                        "DEXVM_TRACE read_page_list: not a List (value={list:?}, native={})",
                        self.ctx
                            .vm()
                            .payload_of(list)
                            .map(|n| {
                                match n {
                                    Native::Json(_) => "Json",
                                    Native::Str(_) => "Str",
                                    Native::SPPage { .. } => "SPPage",
                                    Native::SChapter { .. } => "SChapter",
                                    Native::SManga { .. } => "SManga",
                                    Native::Opaque => "Opaque",
                                    _ => "other",
                                }
                            })
                            .unwrap_or("none")
                    );
                }
                return Err(JvmError::Resolution("not a List".into()));
            }
        };
        if std::env::var("DEXVM_TRACE").is_ok() {
            eprintln!("DEXVM_TRACE read_page_list: items={}", items.len());
            if let Some(first) = items.first() {
                eprintln!(
                    "DEXVM_TRACE read_page_list: first item raw={first:?} class={}",
                    match first {
                        JValue::Obj(o) => {
                            let cls = self.ctx.vm().arena.objects[*o as usize].class;
                            format!("{} (idx {o})", self.ctx.vm().class_desc_str(cls))
                        }
                        _ => "-".to_string(),
                    }
                );
                let n = self.ctx.vm().payload_of(*first);
                eprintln!(
                    "DEXVM_TRACE read_page_list: first item payload={}",
                    match n {
                        Some(Native::SPPage { .. }) => "SPPage",
                        Some(Native::Str(_)) => "Str",
                        Some(Native::Json(_)) => "Json",
                        Some(Native::Opaque) => "Opaque",
                        Some(_) => "other",
                        None => "none",
                    }
                );
            }
        }
        let mut out = Vec::with_capacity(items.len());
        for p in items {
            if let Some(Native::SPPage {
                index,
                name,
                url,
                image_url,
            }) = self.ctx.vm().payload_of(p)
            {
                out.push(PageRef {
                    index,
                    name,
                    url,
                    image_url,
                });
            }
        }
        Ok(out)
    }

    // wasm: preserve Filter kind, typed state, and nested Group children.
    fn read_filters(&mut self, flist: JValue) -> Result<Vec<FilterDef>, JvmError> {
        let items = match self.ctx.vm().payload_of(flist) {
            Some(Native::SFilterList(items)) => items,
            _ => return Err(JvmError::Resolution("not a FilterList".into())),
        };
        let mut out = Vec::with_capacity(items.len());
        for f in items {
            if let Some(def) = self.read_filter_item(f)? {
                out.push(def);
            }
        }
        Ok(out)
    }

    fn read_filter_item(&mut self, f: JValue) -> Result<Option<FilterDef>, JvmError> {
        let JValue::Obj(id) = f else {
            return Ok(None);
        };
        let kind = self.filter_kind(id);
        let Some(Native::SFilter {
            name,
            state,
            is_checked,
            options,
            children,
            text_value,
        }) = self.ctx.vm().payload_of(f)
        else {
            return Ok(None);
        };
        match kind {
            FilterKind::Header | FilterKind::Separator => Ok(Some(FilterDef {
                kind,
                name,
                state: FilterValue::None,
                options: Vec::new(),
                children: Vec::new(),
            })),
            FilterKind::Select | FilterKind::TriState => Ok(Some(FilterDef {
                kind,
                name,
                state: FilterValue::Index(state),
                options: self.str_options(options)?,
                children: Vec::new(),
            })),
            FilterKind::CheckBox => Ok(Some(FilterDef {
                kind,
                name,
                state: FilterValue::Bool(is_checked),
                options: Vec::new(),
                children: Vec::new(),
            })),
            FilterKind::Text => Ok(Some(FilterDef {
                kind,
                name,
                state: FilterValue::Text(text_value),
                options: Vec::new(),
                children: Vec::new(),
            })),
            FilterKind::Sort => {
                let sel = children.first().copied().and_then(|v| {
                    if v.is_null_ref() {
                        return None;
                    }
                    match self.ctx.vm().payload_of(v) {
                        Some(Native::SortSelection { index, ascending }) => {
                            Some(SortState { index, ascending })
                        }
                        _ => None,
                    }
                });
                Ok(Some(FilterDef {
                    kind,
                    name,
                    state: FilterValue::Sort(sel),
                    options: self.str_options(options)?,
                    children: Vec::new(),
                }))
            }
            FilterKind::Group => {
                let mut child_defs = Vec::with_capacity(children.len());
                for c in children {
                    if let Some(def) = self.read_filter_item(c)? {
                        child_defs.push(def);
                    }
                }
                Ok(Some(FilterDef {
                    kind,
                    name,
                    state: FilterValue::None,
                    options: Vec::new(),
                    children: child_defs,
                }))
            }
            FilterKind::Plain => Ok(Some(FilterDef {
                kind,
                name,
                state: FilterValue::Index(state),
                options: self.str_options(options)?,
                children: Vec::new(),
            })),
        }
    }

    fn str_options(&mut self, options: Vec<JValue>) -> Result<Vec<String>, JvmError> {
        let mut out = Vec::with_capacity(options.len());
        for o in options {
            if let Some(s) = self.ctx.vm().str_of_jvalue(o) {
                out.push(s);
            } else if let JValue::Obj(id) = o {
                // wasm: Filter.Select<V> may hold non-String options (displayed via toString()).
                if let Ok(v) = self
                    .ctx
                    .invoke_on(id, "toString", "()Ljava/lang/String;", &[])
                {
                    if let Some(s) = self.ctx.vm().str_of_jvalue(v) {
                        out.push(s);
                    }
                }
            }
        }
        Ok(out)
    }

    // wasm: match exact Tachiyomi Filter subclass descriptors along the superclass chain.
    fn filter_kind(&mut self, obj: u32) -> FilterKind {
        let mut cid = self.ctx.vm().arena.objects[obj as usize].class;
        loop {
            let cid_now = cid;
            let (desc_id, sup) = {
                let Some(c) = self.ctx.vm().classes.get(cid_now as usize) else {
                    break;
                };
                (c.descriptor, c.superclass)
            };
            let desc = self.ctx.vm().str_of(desc_id);
            match desc {
                "Leu/kanade/tachiyomi/source/model/Filter$Header;" => return FilterKind::Header,
                "Leu/kanade/tachiyomi/source/model/Filter$Separator;" => {
                    return FilterKind::Separator;
                }
                "Leu/kanade/tachiyomi/source/model/Filter$Select;" => return FilterKind::Select,
                "Leu/kanade/tachiyomi/source/model/Filter$Text;" => return FilterKind::Text,
                "Leu/kanade/tachiyomi/source/model/Filter$CheckBox;" => {
                    return FilterKind::CheckBox;
                }
                "Leu/kanade/tachiyomi/source/model/Filter$TriState;" => {
                    return FilterKind::TriState;
                }
                "Leu/kanade/tachiyomi/source/model/Filter$Group;" => return FilterKind::Group,
                "Leu/kanade/tachiyomi/source/model/Filter$Sort;" => return FilterKind::Sort,
                "Leu/kanade/tachiyomi/source/model/Filter;" => return FilterKind::Plain,
                s if s == FILTER_LIST => return FilterKind::Plain,
                _ => {}
            }
            match sup {
                Some(s) if s != cid_now => cid = s,
                _ => break,
            }
        }
        FilterKind::Plain
    }

    fn alloc_manga(&mut self, m: &Manga) -> Result<JValue, JvmError> {
        let memo = self.alloc_memo(m.memo.as_deref())?;
        let update_strategy = match m.update_strategy.as_deref() {
            Some("ONLY_FETCH_ONCE") => crate::vm::native::lazy_update_strategy_once(self.ctx.vm()),
            Some("ALWAYS_UPDATE") => crate::vm::native::lazy_update_strategy_always(self.ctx.vm()),
            _ => JValue::Null,
        };
        let cid = self.ctx.vm().ensure_class_by_desc(SMANGA)?;
        let payload = Native::SManga {
            title: m.title.clone(),
            author: Some(m.author.clone()).filter(|s| !s.is_empty()),
            artist: Some(m.artist.clone()).filter(|s| !s.is_empty()),
            description: Some(m.description.clone()).filter(|s| !s.is_empty()),
            genre: Some(m.genre.clone()).filter(|s| !s.is_empty()),
            status: m.status,
            thumbnail_url: m.thumbnail_url.clone(),
            url: m.url.clone(),
            update_strategy,
            initialized: false,
            memo,
        };
        Ok(JValue::Obj(self.ctx.vm().arena.alloc(
            cid,
            Vec::new(),
            Some(payload),
        )))
    }

    // wasm: allocate SChapter preserving date_upload, scanlator, chapter_number, and ext-lib 1.6 memo.
    fn alloc_chapter(&mut self, c: &Chapter) -> Result<JValue, JvmError> {
        let memo = self.alloc_memo(c.memo.as_deref())?;
        let cid = self.ctx.vm().ensure_class_by_desc(SCHAPTER)?;
        let payload = Native::SChapter {
            name: c.name.clone(),
            url: c.url.clone(),
            date_upload: c.date_upload,
            scanlator: c.scanlator.clone(),
            chapter_number: c.chapter_number,
            memo,
        };
        Ok(JValue::Obj(self.ctx.vm().arena.alloc(
            cid,
            Vec::new(),
            Some(payload),
        )))
    }

    // wasm: follow Mihon UI — obtain the extension's real FilterList via
    // obtain_filter_list() (which handles both classic and KeiSource filter
    // fetching + caching) and mutate the host-supplied states onto those actual
    // subclass instances so `is XxxFilter` / `filterIsInstance<T>()` work.
    fn build_filter_list(
        &mut self,
        src: &Source,
        states: &[FilterState],
    ) -> Result<JValue, JvmError> {
        let flist = match self.obtain_filter_list(src) {
            Ok(v) if matches!(self.ctx.vm().payload_of(v), Some(Native::SFilterList(_))) => v,
            Ok(_) | Err(JvmError::Resolution(_)) => {
                let cid = self.ctx.vm().ensure_class_by_desc(FILTER_LIST)?;
                JValue::Obj(self.ctx.vm().arena.alloc(
                    cid,
                    Vec::new(),
                    Some(Native::SFilterList(Vec::new())),
                ))
            }
            Err(e) => return Err(e),
        };
        if states.is_empty() {
            return Ok(flist);
        }
        let items = match self.ctx.vm().payload_of(flist) {
            Some(Native::SFilterList(items)) => items,
            _ => return Ok(flist),
        };
        self.apply_filter_states(&items, states)?;
        Ok(flist)
    }

    fn filter_name_of(&mut self, item: JValue) -> Option<String> {
        match self.ctx.vm().payload_of(item) {
            Some(Native::SFilter { name, .. }) => Some(name),
            _ => None,
        }
    }

    fn apply_filter_states(
        &mut self,
        items: &[JValue],
        states: &[FilterState],
    ) -> Result<(), JvmError> {
        let item_names: Vec<String> = items
            .iter()
            .map(|&it| self.filter_name_of(it).unwrap_or_default())
            .collect();
        let positional = states.len() == items.len()
            && states
                .iter()
                .zip(item_names.iter())
                .all(|(s, name)| s.name.is_empty() || s.name == *name);
        if positional {
            for (&item, st) in items.iter().zip(states.iter()) {
                self.apply_filter_value(item, &st.state)?;
            }
            return Ok(());
        }
        let mut used = vec![false; items.len()];
        for st in states {
            if st.name.is_empty() {
                continue;
            }
            if let Some(idx) = item_names
                .iter()
                .enumerate()
                .position(|(i, name)| !used[i] && name == &st.name)
            {
                used[idx] = true;
                self.apply_filter_value(items[idx], &st.state)?;
            }
        }
        Ok(())
    }

    fn apply_filter_value(
        &mut self,
        item: JValue,
        value: &FilterValue,
    ) -> Result<(), JvmError> {
        let JValue::Obj(id) = item else {
            return Ok(());
        };
        let kind = self.filter_kind(id);
        match (kind, value) {
            (FilterKind::Group, FilterValue::Group(child_states)) => {
                let children = match self.ctx.vm().payload_of(item) {
                    Some(Native::SFilter { children, .. }) => children,
                    _ => return Ok(()),
                };
                self.apply_filter_states(&children, child_states)?;
            }
            (FilterKind::Select | FilterKind::TriState | FilterKind::Plain, FilterValue::Index(v)) => {
                if let Some(Native::SFilter { state, .. }) =
                    self.ctx.vm().arena.objects[id as usize].native.as_mut()
                {
                    *state = *v;
                }
            }
            (FilterKind::CheckBox, FilterValue::Bool(b)) => {
                if let Some(Native::SFilter { is_checked, .. }) =
                    self.ctx.vm().arena.objects[id as usize].native.as_mut()
                {
                    *is_checked = *b;
                }
            }
            (FilterKind::CheckBox, FilterValue::Index(v)) => {
                if let Some(Native::SFilter { is_checked, .. }) =
                    self.ctx.vm().arena.objects[id as usize].native.as_mut()
                {
                    *is_checked = *v != 0;
                }
            }
            (FilterKind::Text, FilterValue::Text(s)) => {
                if let Some(Native::SFilter { text_value, .. }) =
                    self.ctx.vm().arena.objects[id as usize].native.as_mut()
                {
                    *text_value = s.clone();
                }
            }
            (FilterKind::Sort, FilterValue::Sort(sel)) => {
                let sel_val = match sel {
                    Some(s) => {
                        let cid = self.ctx.vm().ensure_class_by_desc(
                            "Leu/kanade/tachiyomi/source/model/Filter$Sort$Selection;",
                        )?;
                        JValue::Obj(self.ctx.vm().arena.alloc(
                            cid,
                            Vec::new(),
                            Some(Native::SortSelection {
                                index: s.index,
                                ascending: s.ascending,
                            }),
                        ))
                    }
                    None => JValue::Null,
                };
                if let Some(Native::SFilter { children, .. }) =
                    self.ctx.vm().arena.objects[id as usize].native.as_mut()
                {
                    if children.is_empty() {
                        children.push(sel_val);
                    } else {
                        children[0] = sel_val;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Allocates a shim continuation so suspend-style dex functions
    /// (`getPopularManga`, `getSearchManga`, ...) run their coroutine state
    /// machine to completion synchronously: every network native resolves
    /// inline, the frame never actually suspends, and the finished value is
    /// returned directly instead of `COROUTINE_SUSPENDED`.
    fn suspend_cont(&mut self) -> Result<JValue, JvmError> {
        let cid = self
            .ctx
            .vm()
            .ensure_class_by_desc("Lkotlin/coroutines/jvm/internal/ContinuationImpl;")?;
        Ok(JValue::Obj(self.ctx.vm().alloc_instance(cid)?))
    }

    /// `getPopularManga` (suspend) — the coroutine entry point used by
    /// modern keiyoushi sources (request/parse pairs are stubbed there).
    pub fn popular_coro(&mut self, src: &Source, page: i32) -> Result<MangaPages, JvmError> {
        let cont = self.suspend_cont()?;
        let out = self.ctx.invoke_on(
            src.inst,
            "getPopularManga",
            "(ILkotlin/coroutines/Continuation;)Ljava/lang/Object;",
            &[JValue::Int(page), cont],
        )?;
        self.manga_pages(out)
    }

    /// `getLatestUpdates` (suspend).
    pub fn latest_coro(&mut self, src: &Source, page: i32) -> Result<MangaPages, JvmError> {
        let cont = self.suspend_cont()?;
        let out = self.ctx.invoke_on(
            src.inst,
            "getLatestUpdates",
            "(ILkotlin/coroutines/Continuation;)Ljava/lang/Object;",
            &[JValue::Int(page), cont],
        )?;
        self.manga_pages(out)
    }

    /// `getSearchManga` (suspend), with the query plus per-filter states.
    pub fn search_coro(
        &mut self,
        src: &Source,
        page: i32,
        query: &str,
        filters: &[FilterState],
    ) -> Result<MangaPages, JvmError> {
        let flist = self.build_filter_list(src, filters)?;
        let query_obj = self.ctx.vm().alloc_string(query);
        let cont = self.suspend_cont()?;
        let out = self.ctx.invoke_on(
            src.inst,
            "getSearchManga",
            "(ILjava/lang/String;Leu/kanade/tachiyomi/source/model/FilterList;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
            &[JValue::Int(page), query_obj, flist, cont],
        )?;
        self.manga_pages(out)
    }

    /// `getPageList` (suspend) against a synthetic chapter ref.
    pub fn pages_coro(
        &mut self,
        src: &Source,
        chapter: &Chapter,
    ) -> Result<Vec<PageRef>, JvmError> {
        let c = self.alloc_chapter(chapter)?;
        let cont = self.suspend_cont()?;
        let out = self.ctx.invoke_on(
            src.inst,
            "getPageList",
            "(Leu/kanade/tachiyomi/source/model/SChapter;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
            &[c, cont],
        )?;
        self.read_page_list(out)
    }

    /// `getMangaUpdate` (suspend) — the combined details+chapters entry point
    /// of the tachiyomix 1.6 era, which is what mihon 0.20.1+ calls instead
    /// of `getMangaDetails`/`getChapterList`. Returns the `SMangaUpdate`
    /// object; the caller reads the manga or chapter half off it.
    pub fn manga_update_coro(
        &mut self,
        src: &Source,
        manga: &Manga,
        fetch_details: bool,
        fetch_chapters: bool,
    ) -> Result<JValue, JvmError> {
        let m = self.alloc_manga(manga)?;
        let cid = self
            .ctx
            .vm()
            .ensure_class_by_desc("Ljava/util/ArrayList;")?;
        let empty_list = JValue::Obj(self.ctx.vm().arena.alloc(
            cid,
            Vec::new(),
            Some(Native::List(Vec::new())),
        ));
        let cont = self.suspend_cont()?;
        self.ctx.invoke_on(
            src.inst,
            "getMangaUpdate",
            "(Leu/kanade/tachiyomi/source/model/SManga;Ljava/util/List;ZZLkotlin/coroutines/Continuation;)Ljava/lang/Object;",
            &[
                m,
                empty_list,
                JValue::Int(i32::from(fetch_details)),
                JValue::Int(i32::from(fetch_chapters)),
                cont,
            ],
        )
    }

    /// `getImageUrl(page)` — the lazy image-URL step. Sources that need to
    /// fetch the reader page before they know the image URL override this as
    /// a suspend function (Dragon Ball Multiverse) or a plain function
    /// (older API); try both shapes.
    pub fn try_get_image_url(&mut self, src: &Source, page: &PageRef) -> Option<String> {
        let cid = self
            .ctx
            .vm()
            .ensure_class_by_desc("Leu/kanade/tachiyomi/source/model/Page;")
            .ok()?;
        let obj = JValue::Obj(self.ctx.vm().arena.alloc(
            cid,
            Vec::new(),
            Some(Native::SPPage {
                index: page.index,
                name: page.name.clone(),
                url: page.url.clone(),
                image_url: page.image_url.clone(),
            }),
        ));
        let mut out = None;
        if let Ok(cont) = self.suspend_cont() {
            out = self
                .ctx
                .invoke_on(
                    src.inst,
                    "getImageUrl",
                    "(Leu/kanade/tachiyomi/source/model/Page;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
                    &[obj, cont],
                )
                .ok();
        }
        if out.is_none() {
            out = self
                .ctx
                .invoke_on(
                    src.inst,
                    "getImageUrl",
                    "(Leu/kanade/tachiyomi/source/model/Page;)Ljava/lang/String;",
                    &[obj],
                )
                .ok();
        }
        out.and_then(|v| self.ctx.vm().str_of_jvalue(v))
            .filter(|s| !s.is_empty())
    }

    /// `getMangaUpdate(..., true, false)` read as a manga.
    pub fn manga_update_details(&mut self, src: &Source, manga: &Manga) -> Result<Manga, JvmError> {
        let out = self.manga_update_coro(src, manga, true, false)?;
        let JValue::Obj(out_id) = out else {
            return Err(JvmError::Resolution("getMangaUpdate: not an object".into()));
        };
        let smanga = self.ctx.invoke_on(
            out_id,
            "getManga",
            "()Leu/kanade/tachiyomi/source/model/SManga;",
            &[],
        )?;
        self.read_manga(smanga)?
            .ok_or_else(|| JvmError::Resolution("getMangaUpdate: not a SManga".into()))
    }

    /// `getMangaUpdate(..., true, true)` returning both updated manga and chapters
    /// in a single coroutine call.
    // wasm:
    pub fn manga_update(
        &mut self,
        src: &Source,
        manga: &Manga,
        chapters: &[Chapter],
        fetch_details: bool,
        fetch_chapters: bool,
    ) -> Result<(Manga, Vec<Chapter>), JvmError> {
        let m = self.alloc_manga(manga)?;
        let mut ch_objs = Vec::with_capacity(chapters.len());
        for c in chapters {
            ch_objs.push(self.alloc_chapter(c)?);
        }
        let cid = self
            .ctx
            .vm()
            .ensure_class_by_desc("Ljava/util/ArrayList;")?;
        let ch_list = JValue::Obj(self.ctx.vm().arena.alloc(
            cid,
            Vec::new(),
            Some(Native::List(ch_objs)),
        ));
        let cont = self.suspend_cont()?;
        let out = self.ctx.invoke_on(
            src.inst,
            "getMangaUpdate",
            "(Leu/kanade/tachiyomi/source/model/SManga;Ljava/util/List;ZZLkotlin/coroutines/Continuation;)Ljava/lang/Object;",
            &[
                m,
                ch_list,
                JValue::Int(i32::from(fetch_details)),
                JValue::Int(i32::from(fetch_chapters)),
                cont,
            ],
        )?;
        let JValue::Obj(out_id) = out else {
            return Err(JvmError::Resolution("getMangaUpdate: not an object".into()));
        };
        let smanga = self.ctx.invoke_on(
            out_id,
            "getManga",
            "()Leu/kanade/tachiyomi/source/model/SManga;",
            &[],
        )?;
        let updated_manga = self
            .read_manga(smanga)?
            .ok_or_else(|| JvmError::Resolution("getMangaUpdate: not a SManga".into()))?;
        let list = self
            .ctx
            .invoke_on(out_id, "getChapters", "()Ljava/util/List;", &[])?;
        let updated_chapters = self.read_chapter_list(list)?;
        Ok((updated_manga, updated_chapters))
    }

    /// `getMangaUpdate(..., false, true)` read as a chapter list.
    pub fn manga_update_chapters(
        &mut self,
        src: &Source,
        manga: &Manga,
    ) -> Result<Vec<Chapter>, JvmError> {
        let out = self.manga_update_coro(src, manga, false, true)?;
        let JValue::Obj(out_id) = out else {
            return Err(JvmError::Resolution("getMangaUpdate: not an object".into()));
        };
        let list = self
            .ctx
            .invoke_on(out_id, "getChapters", "()Ljava/util/List;", &[])?;
        self.read_chapter_list(list)
    }

    /// Fetches the plaintext bytes of a page image through the extension's
    /// own OkHttpClient, so client-side interceptors (IMGX-style decrypt,
    /// per-host auth, custom headers) run exactly like in mihon:
    /// `getClient()` → `newCall(request)` → `execute()`.
    ///
    /// Extensions without decrypt interceptors simply return the raw bytes;
    /// the request carries no extra headers beyond what the extension's
    /// client and the registered host-header resolver add.
    // wasm: resolve `HttpSource.headers` (`headersBuilder()` + `configureHeaders()`),
    // filling `User-Agent` from `default_user_agent` only when absent or empty.
    pub fn source_headers(&mut self, src: &Source) -> Result<Vec<(String, String)>, JvmError> {
        let hdrs = self
            .ctx
            .invoke_on(src.inst, "getHeaders", "()Lokhttp3/Headers;", &[])?;
        let mut entries = match self.ctx.vm().payload_of(hdrs) {
            Some(Native::Headers(h)) => h,
            _ => Vec::new(),
        };
        if let Some(ua) = self
            .ctx
            .vm()
            .default_user_agent
            .as_ref()
            .filter(|s| !s.is_empty())
            .cloned()
        {
            if !entries
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("User-Agent") && !v.is_empty())
            {
                entries.retain(|(k, _)| !k.eq_ignore_ascii_case("User-Agent"));
                entries.push(("User-Agent".to_string(), ua));
            }
        }
        Ok(entries)
    }

    pub fn image_data(&mut self, src: &Source, url: &str) -> Result<Vec<u8>, JvmError> {
        let headers = self.source_headers(src).unwrap_or_default();
        let client = self
            .ctx
            .invoke_on(src.inst, "getClient", "()Lokhttp3/OkHttpClient;", &[])?;
        let cid = self.ctx.vm().ensure_class_by_desc("Lokhttp3/Request;")?;
        let req = JValue::Obj(self.ctx.vm().arena.alloc(
            cid,
            Vec::new(),
            Some(Native::Request {
                url: url.to_string(),
                method: "GET".to_string(),
                headers,
                body: None,
                tags: Vec::new(),
            }),
        ));
        let call = self.ctx.invoke_on(
            client.as_obj(),
            "newCall",
            "(Lokhttp3/Request;)Lokhttp3/Call;",
            &[req],
        )?;
        let resp = self
            .ctx
            .invoke_on(call.as_obj(), "execute", "()Lokhttp3/Response;", &[])?;
        match self.ctx.vm().payload_of(resp) {
            Some(Native::Response { code, .. }) if !(200..300).contains(&code) => {
                // wasm: mirror Mihon HttpSource.getImage (`awaitSuccess`): fail on non-2xx.
                let ex = self
                    .ctx
                    .vm()
                    .throwable_of("Leu/kanade/tachiyomi/network/HttpException;", &format!("HTTP {code}"));
                Err(JvmError::Uncaught(ex))
            }
            Some(Native::Response { body: Some(b), .. }) => Ok(b.clone()),
            Some(Native::Response { body: None, .. }) => Ok(Vec::new()),
            _ => Err(JvmError::Resolution(
                "image request did not yield a Response payload".into(),
            )),
        }
    }
}

#[allow(dead_code)]
fn empty_chapter(url: String, name: String) -> Native {
    Native::SChapter {
        name,
        url,
        date_upload: 0,
        scanlator: String::new(),
        chapter_number: 0.0,
        memo: JValue::Null,
    }
}
