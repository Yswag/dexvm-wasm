//! java.text.SimpleDateFormat host shims.

use crate::vm::native::*;

// TimeZone helpers (moved from java/text timezone.rs section).

pub(crate) fn date_format_set_time_zone(vm: &mut Vm, args: &[JValue]) -> R {
    let zone = match payload(vm, args[1]) {
        Some(Native::TimeZone(z)) => z.clone(),
        _ => "UTC".to_string(),
    };
    let Some(Native::DateFormatter { zone: dst, .. }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    *dst = zone;
    Ok(JValue::Null)
}

pub(crate) fn simple_date_format_init(vm: &mut Vm, args: &[JValue]) -> R {
    let pat = jstr(vm, args[1])?;
    let Some(Native::DateFormatter { pattern, .. }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    *pattern = pat;
    Ok(JValue::Null)
}

pub(crate) fn simple_date_format_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern = match payload(vm, args[0]) {
        Some(Native::DateFormatter { pattern, .. }) => pattern.clone(),
        _ => return Err(npe(vm)),
    };
    Ok(new_str(vm, &pattern))
}

/// `parse(String, ParsePosition)` returns null and keeps the position when the
/// text does not match; `parse(String)` throws.
pub(crate) fn simple_date_format_parse(vm: &mut Vm, args: &[JValue]) -> R {
    use super::super::r#time::pattern::{parse, Style};
    let text = jstr(vm, args[1])?;
    let (pattern, zone) = match payload(vm, args[0]) {
        Some(Native::DateFormatter { pattern, zone }) => (pattern.clone(), zone.clone()),
        _ => return Err(npe(vm)),
    };
    let position = args.get(2).copied();
    let start = match position.and_then(|v| payload(vm, v)) {
        Some(Native::ParsePosition(i)) => (*i).max(0) as usize,
        _ => 0,
    };
    let start = u16str(&u16(&text)[..start.min(u16len(&text))]).len();
    let Some((fields, end)) = parse(&text, &pattern, start, Style::Simple) else {
        if position.is_some() {
            return Ok(JValue::Null);
        }
        let message = format!("Unparseable date: \"{text}\"");
        let class = "Ljava/text/ParseException;";
        return Err(NatErr::Throw(vm.throwable_of(class, message)));
    };
    let end = u16len(&text[..end]) as i32;
    if let Some(Native::ParsePosition(dst)) = position.and_then(|v| payload_mut(vm, v)) {
        *dst = end;
    }
    let millis = fields.lenient_millis(&zone);
    alloc(vm, "Ljava/util/Date;", Native::Date(millis))
}

/// Native methods for Ljava/text/SimpleDateFormat;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Ljava/text/SimpleDateFormat;",
        "<init>",
        "(Ljava/lang/String;Ljava/util/Locale;)V",
        true,
        simple_date_format_init
    ),
    ne!(
        "Ljava/text/SimpleDateFormat;",
        "<init>",
        "(Ljava/lang/String;)V",
        true,
        simple_date_format_init
    ),
    ne!(
        "Ljava/text/SimpleDateFormat;",
        "parse",
        "(Ljava/lang/String;Ljava/text/ParsePosition;)Ljava/util/Date;",
        true,
        simple_date_format_parse
    ),
    ne!(
        "Ljava/text/SimpleDateFormat;",
        "parse",
        "(Ljava/lang/String;)Ljava/util/Date;",
        true,
        simple_date_format_parse
    ),
    ne!(
        "Ljava/text/SimpleDateFormat;",
        "toString",
        "()Ljava/lang/String;",
        true,
        simple_date_format_to_string
    ),
];
