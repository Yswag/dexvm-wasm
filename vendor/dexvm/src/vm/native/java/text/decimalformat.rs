//! java.text.DecimalFormat / DecimalFormatSymbols host shims. The pattern
//! is stored verbatim and reparsed on every `format` call — cheap enough
//! given these are one-off calls, not a hot loop.

use crate::vm::native::*;

fn decimal_format_init(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern = jstr(vm, args[1]).unwrap_or_else(|_| "#,##0.###".to_string());
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::Str(pattern));
    Ok(JValue::Null)
}

fn decimal_format_symbols_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::Opaque);
    Ok(JValue::Null)
}

fn decimal_format_symbols_get_instance(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Ljava/text/DecimalFormatSymbols;", Native::Opaque)
}

// wasm: grouping separators are the same for every locale here.
fn number_format_integer_instance(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Ljava/text/NumberFormat;",
        Native::Str("#,##0".to_string()),
    )
}

/// Digits in groups of `size` from the right.
fn group_integer(digits: &str, size: usize) -> String {
    let mut out = String::with_capacity(digits.len() + digits.len() / size);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % size == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Formats with a pattern such as `#,##0.00` or `0.#%`; a pattern for negative
/// numbers is not supported.
fn format_decimal(pattern: &str, value: f64) -> String {
    let positive = pattern.split(';').next().unwrap_or(pattern);
    let is_digit = |c: char| matches!(c, '#' | '0' | ',' | '.');
    let start = positive.find(is_digit).unwrap_or(positive.len());
    let end = positive.rfind(is_digit).map_or(start, |at| at + 1);
    let literal = |text: &str| text.replace('\'', "");
    let (prefix, suffix) = (literal(&positive[..start]), literal(&positive[end..]));
    let (whole, fraction) = positive[start..end].split_once('.').unwrap_or((&positive[start..end], ""));
    let count = |text: &str, wanted: &str| text.chars().filter(|c| wanted.contains(*c)).count();
    let value = if suffix.contains('%') || prefix.contains('%') { value * 100.0 } else { value };
    if value.is_nan() {
        return "NaN".to_string();
    }

    let text = format!("{:.*}", count(fraction, "#0"), value.abs());
    let (digits, decimals) = text.split_once('.').unwrap_or((&text, ""));
    let min_decimals = count(fraction, "0");
    let mut decimals = decimals.to_string();
    while decimals.len() > min_decimals && decimals.ends_with('0') {
        decimals.pop();
    }
    let min_digits = count(whole, "0").max(usize::from(whole.contains('#')));
    let mut digits = format!("{:0>min_digits$}", digits.trim_start_matches('0'));
    if let Some(at) = whole.rfind(',') {
        digits = group_integer(&digits, (whole.len() - at - 1).max(1));
    }
    let is_zero = text.bytes().all(|b| matches!(b, b'0' | b'.'));
    let sign = if value < 0.0 && !is_zero { "-" } else { "" };
    let point = if decimals.is_empty() { "" } else { "." };
    format!("{sign}{prefix}{digits}{point}{decimals}{suffix}")
}

fn decimal_format_format_double(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern = match payload(vm, args[0]) {
        Some(Native::Str(p)) => p.clone(),
        _ => return Err(npe(vm)),
    };
    Ok(new_str(
        vm,
        &format_decimal(&pattern, double_of(vm, args[1])),
    ))
}

fn decimal_format_format_long(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern = match payload(vm, args[0]) {
        Some(Native::Str(p)) => p.clone(),
        _ => return Err(npe(vm)),
    };
    Ok(new_str(
        vm,
        &format_decimal(&pattern, long_of(vm, args[1]) as f64),
    ))
}

// wasm: java.text.Format.format(Object) inherited by DecimalFormat (used by Webtoons.com).
fn decimal_format_format_object(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern = match payload(vm, args[0]) {
        Some(Native::Str(p)) => p.clone(),
        _ => return Err(npe(vm)),
    };
    let val = match args[1] {
        JValue::Double(d) => d,
        JValue::Float(f) => f as f64,
        JValue::Long(l) => l as f64,
        JValue::Int(i) => i as f64,
        JValue::Obj(_) => match payload(vm, args[1]) {
            Some(Native::DoubleBox(d)) => *d,
            Some(Native::FloatBox(f)) => *f as f64,
            Some(Native::LongBox(l)) => *l as f64,
            Some(Native::IntBox(i)) => *i as f64,
            Some(Native::Str(s)) => s.trim().parse::<f64>().unwrap_or(0.0),
            _ => double_of(vm, args[1]),
        },
        JValue::Null => return Err(iae(vm, "Cannot format null")),
    };
    Ok(new_str(vm, &format_decimal(&pattern, val)))
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Ljava/text/NumberFormat;",
        "getIntegerInstance",
        "(Ljava/util/Locale;)Ljava/text/NumberFormat;",
        false,
        number_format_integer_instance
    ),
    ne!(
        "Ljava/text/NumberFormat;",
        "format",
        "(D)Ljava/lang/String;",
        true,
        decimal_format_format_double
    ),
    ne!(
        "Ljava/text/NumberFormat;",
        "format",
        "(J)Ljava/lang/String;",
        true,
        decimal_format_format_long
    ),
    ne!(
        "Ljava/text/DecimalFormat;",
        "<init>",
        "(Ljava/lang/String;)V",
        true,
        decimal_format_init
    ),
    ne!(
        "Ljava/text/DecimalFormat;",
        "<init>",
        "(Ljava/lang/String;Ljava/text/DecimalFormatSymbols;)V",
        true,
        decimal_format_init
    ),
    ne!(
        "Ljava/text/DecimalFormat;",
        "format",
        "(D)Ljava/lang/String;",
        true,
        decimal_format_format_double
    ),
    ne!(
        "Ljava/text/DecimalFormat;",
        "format",
        "(J)Ljava/lang/String;",
        true,
        decimal_format_format_long
    ),
    ne!(
        "Ljava/text/DecimalFormat;",
        "format",
        "(Ljava/lang/Object;)Ljava/lang/String;",
        true,
        decimal_format_format_object
    ),
    ne!(
        "Ljava/text/DecimalFormatSymbols;",
        "<init>",
        "(Ljava/util/Locale;)V",
        true,
        decimal_format_symbols_init
    ),
    ne!(
        "Ljava/text/DecimalFormatSymbols;",
        "getInstance",
        "(Ljava/util/Locale;)Ljava/text/DecimalFormatSymbols;",
        false,
        decimal_format_symbols_get_instance
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_grouping_and_fraction_digits() {
        assert_eq!(format_decimal("#,##0.00", 1234.5), "1,234.50");
        assert_eq!(format_decimal("0.##", 3.0), "3");
        assert_eq!(format_decimal("0.##", 3.14159), "3.14");
        assert_eq!(format_decimal("#,##0.###", -1234567.891), "-1,234,567.891");
    }
}
