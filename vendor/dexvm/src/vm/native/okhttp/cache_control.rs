//! wasm: `okhttp3.CacheControl` and its Builder.

use super::*;
use crate::vm::native::http_cache::CacheControl;

const CONTROL: &str = "Lokhttp3/CacheControl;";
const BUILDER: &str = "Lokhttp3/CacheControl$Builder;";

fn control_alloc(vm: &mut Vm, control: CacheControl) -> R {
    alloc(vm, CONTROL, Native::CacheControl(Box::new(control)))
}

fn control(vm: &mut Vm, v: JValue) -> Result<&mut CacheControl, NatErr> {
    let error = npe(vm);
    match payload_mut(vm, v) {
        Some(Native::CacheControl(control)) => Ok(control),
        _ => Err(error),
    }
}

/// `Request.cacheControl()`.
fn request_cache_control(vm: &mut Vm, args: &[JValue]) -> R {
    let control = match payload(vm, args[0]) {
        Some(Native::Request { headers, .. }) => CacheControl::parse(headers),
        _ => return Err(npe(vm)),
    };
    control_alloc(vm, control)
}

/// `Request.Builder.cacheControl(CacheControl)`: replaces the header, or drops
/// it when there is nothing to say.
pub(crate) fn request_builder_cache_control(vm: &mut Vm, args: &[JValue]) -> R {
    let value = control(vm, args[1])?.to_string();
    let Some(Native::RequestBuilder { headers, .. }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    headers.retain(|(k, _)| !k.eq_ignore_ascii_case("Cache-Control"));
    if !value.is_empty() {
        headers.push(("Cache-Control".into(), value));
    }
    Ok(args[0])
}

macro_rules! getters {
    ($($name:ident => $get:expr),* $(,)?) => {
        $(fn $name(vm: &mut Vm, args: &[JValue]) -> R {
            let get: fn(&CacheControl) -> i32 = $get;
            Ok(JValue::Int(get(control(vm, args[0])?)))
        })*
    };
}
getters! {
    no_cache => |c| c.no_cache.into(),
    no_store => |c| c.no_store.into(),
    max_age_seconds => |c| c.max_age,
    s_max_age_seconds => |c| c.s_max_age,
    is_private => |c| c.is_private.into(),
    is_public => |c| c.is_public.into(),
    must_revalidate => |c| c.must_revalidate.into(),
    max_stale_seconds => |c| c.max_stale,
    min_fresh_seconds => |c| c.min_fresh,
    only_if_cached => |c| c.only_if_cached.into(),
    no_transform => |c| c.no_transform.into(),
    immutable => |c| c.immutable.into(),
}

fn control_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let text = control(vm, args[0])?.to_string();
    Ok(vm.alloc_string(&text))
}

fn companion_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let control = match payload(vm, args[1]) {
        Some(Native::Headers(headers)) => CacheControl::parse(headers),
        _ => return Err(npe(vm)),
    };
    control_alloc(vm, control)
}

fn builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::CacheControl(Default::default()));
    Ok(JValue::Null)
}

fn builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let built = control(vm, args[0])?.clone();
    control_alloc(vm, built)
}

macro_rules! flag_setters {
    ($($name:ident => $field:ident),* $(,)?) => {
        $(fn $name(vm: &mut Vm, args: &[JValue]) -> R {
            control(vm, args[0])?.$field = true;
            Ok(args[0])
        })*
    };
}
flag_setters! {
    set_no_cache => no_cache,
    set_no_store => no_store,
    set_only_if_cached => only_if_cached,
    set_no_transform => no_transform,
    set_immutable => immutable,
}

/// Seconds of a `(Duration)` or `(int, TimeUnit)` argument list. The VM keeps
/// `kotlin.time.Duration` as milliseconds.
fn seconds(vm: &mut Vm, args: &[JValue]) -> Result<i32, NatErr> {
    let millis = match args.get(2) {
        Some(&unit) => {
            let amount = i64::from(int_of(vm, args[1]));
            let unit = to_string_of(vm, unit)?;
            let millis = match unit.as_str() {
                "DAYS" => 86_400_000,
                "HOURS" => 3_600_000,
                "MINUTES" => 60_000,
                "SECONDS" => 1000,
                _ => 1,
            };
            amount.saturating_mul(millis)
        }
        None => long_of(vm, args[1]),
    };
    if millis < 0 {
        return Err(iae(vm, format!("negative duration: {}", millis / 1000)));
    }
    Ok(i32::try_from(millis / 1000).unwrap_or(i32::MAX))
}

macro_rules! duration_setters {
    ($($name:ident => $field:ident),* $(,)?) => {
        $(fn $name(vm: &mut Vm, args: &[JValue]) -> R {
            let value = seconds(vm, args)?;
            control(vm, args[0])?.$field = value;
            Ok(args[0])
        })*
    };
}
duration_setters! {
    set_max_age => max_age,
    set_max_stale => max_stale,
    set_min_fresh => min_fresh,
}

pub(crate) fn lazy_cache_control_companion(vm: &mut Vm) -> JValue {
    opaque_inst(vm, "Lokhttp3/CacheControl$Companion;")
}

pub(crate) fn lazy_cache_control_force_network(vm: &mut Vm) -> JValue {
    let control = CacheControl {
        no_cache: true,
        ..CacheControl::default()
    };
    control_alloc(vm, control).unwrap_or(JValue::Null)
}

pub(crate) fn lazy_cache_control_force_cache(vm: &mut Vm) -> JValue {
    let control = CacheControl {
        only_if_cached: true,
        max_stale: i32::MAX,
        ..CacheControl::default()
    };
    control_alloc(vm, control).unwrap_or(JValue::Null)
}

const WITH_DURATION: &str = "(J)Lokhttp3/CacheControl$Builder;";
const WITH_UNIT: &str = "(ILjava/util/concurrent/TimeUnit;)Lokhttp3/CacheControl$Builder;";
const FLAG: &str = "()Lokhttp3/CacheControl$Builder;";

pub(crate) const CACHE_CONTROL_TABLE: &[NativeEntry] = &[
    ne!("Lokhttp3/Request;", "cacheControl", "()Lokhttp3/CacheControl;", true, request_cache_control),
    ne!("Lokhttp3/Request$Builder;", "cacheControl", "(Lokhttp3/CacheControl;)Lokhttp3/Request$Builder;", true, request_builder_cache_control),
    ne!("Lokhttp3/CacheControl$Companion;", "parse", "(Lokhttp3/Headers;)Lokhttp3/CacheControl;", true, companion_parse),
    ne!(CONTROL, "noCache", "()Z", true, no_cache),
    ne!(CONTROL, "noStore", "()Z", true, no_store),
    ne!(CONTROL, "maxAgeSeconds", "()I", true, max_age_seconds),
    ne!(CONTROL, "sMaxAgeSeconds", "()I", true, s_max_age_seconds),
    ne!(CONTROL, "isPrivate", "()Z", true, is_private),
    ne!(CONTROL, "isPublic", "()Z", true, is_public),
    ne!(CONTROL, "mustRevalidate", "()Z", true, must_revalidate),
    ne!(CONTROL, "maxStaleSeconds", "()I", true, max_stale_seconds),
    ne!(CONTROL, "minFreshSeconds", "()I", true, min_fresh_seconds),
    ne!(CONTROL, "onlyIfCached", "()Z", true, only_if_cached),
    ne!(CONTROL, "noTransform", "()Z", true, no_transform),
    ne!(CONTROL, "immutable", "()Z", true, immutable),
    ne!(CONTROL, "toString", "()Ljava/lang/String;", true, control_to_string),
    ne!(BUILDER, "<init>", "()V", true, builder_init),
    ne!(BUILDER, "build", "()Lokhttp3/CacheControl;", true, builder_build),
    ne!(BUILDER, "noCache", FLAG, true, set_no_cache),
    ne!(BUILDER, "noStore", FLAG, true, set_no_store),
    ne!(BUILDER, "onlyIfCached", FLAG, true, set_only_if_cached),
    ne!(BUILDER, "noTransform", FLAG, true, set_no_transform),
    ne!(BUILDER, "immutable", FLAG, true, set_immutable),
    ne!(BUILDER, "maxAge-LRDsOJo", WITH_DURATION, true, set_max_age),
    ne!(BUILDER, "maxStale-LRDsOJo", WITH_DURATION, true, set_max_stale),
    ne!(BUILDER, "minFresh-LRDsOJo", WITH_DURATION, true, set_min_fresh),
    ne!(BUILDER, "maxAge", WITH_UNIT, true, set_max_age),
    ne!(BUILDER, "maxStale", WITH_UNIT, true, set_max_stale),
    ne!(BUILDER, "minFresh", WITH_UNIT, true, set_min_fresh),
];
