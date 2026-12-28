//! java.lang.String host shims.

use crate::vm::native::*;

// java.lang.String
// ---------------------------------------------------------------------------

pub(crate) fn string_init(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

pub(crate) fn string_init_copy(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[1])?;
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::Str(dst) => *dst = s,
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) fn string_init_chars(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Array(ArrayData::Char(cs))) = payload(vm, args[1]) else {
        return Err(npe(vm));
    };
    let s = u16str(cs);
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::Str(dst) => *dst = s,
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) fn string_init_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let b = match payload(vm, args[1]) {
        Some(Native::Array(ArrayData::Byte(bs))) => bs.clone(),
        _ => return Err(npe(vm)),
    };
    let charset = if args.len() > 2 {
        jstr(vm, args[2]).ok().unwrap_or_default()
    } else {
        String::new()
    };
    let s = decode_bytes(&b, &charset);
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::Str(dst) => *dst = s,
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

/// `String(byte[] bytes, int offset, int length, Charset charset)`.
pub(crate) fn string_init_bytes_range(vm: &mut Vm, args: &[JValue]) -> R {
    let b = match payload(vm, args[1]) {
        Some(Native::Array(ArrayData::Byte(bs))) => bs.clone(),
        _ => return Err(npe(vm)),
    };
    let off = int_of(vm, args[2]).max(0) as usize;
    let len = int_of(vm, args[3]).max(0) as usize;
    let end = off.saturating_add(len).min(b.len());
    let slice = if off <= end { &b[off..end] } else { &[] };
    let charset = jstr(vm, args[4]).ok().unwrap_or_default();
    let s = decode_bytes(slice, &charset);
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::Str(dst) => *dst = s,
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

/// `String(char[] value, int offset, int count)`.
pub(crate) fn string_init_chars_range(vm: &mut Vm, args: &[JValue]) -> R {
    let cs = match payload(vm, args[1]) {
        Some(Native::Array(ArrayData::Char(cs))) => cs.clone(),
        _ => return Err(npe(vm)),
    };
    let off = int_of(vm, args[2]).max(0) as usize;
    let len = int_of(vm, args[3]).max(0) as usize;
    let end = off.saturating_add(len).min(cs.len());
    let slice = if off <= end { &cs[off..end] } else { &[] };
    let s = u16str(slice);
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::Str(dst) => *dst = s,
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) fn decode_bytes(bs: &[i8], charset: &str) -> String {
    let bytes: Vec<u8> = bs.iter().map(|&b| b as u8).collect();
    let name = if charset.trim().is_empty() { "UTF-8" } else { charset };
    decode_labeled(&bytes, name).unwrap_or_else(|| String::from_utf8_lossy(&bytes).into_owned())
}

pub(crate) fn encode_bytes(s: &str, charset: &str) -> Vec<i8> {
    let up = charset.trim().to_uppercase();
    if matches!(up.as_str(), "UTF-16LE" | "UTF16LE" | "UTF_16LE") {
        return s.encode_utf16().flat_map(|u| u.to_le_bytes()).map(|b| b as i8).collect();
    }
    if matches!(up.as_str(), "UTF-16BE" | "UTF16BE" | "UTF_16BE") {
        return s.encode_utf16().flat_map(|u| u.to_be_bytes()).map(|b| b as i8).collect();
    }
    if matches!(up.as_str(), "US-ASCII" | "ASCII" | "US_ASCII") {
        return s.chars().map(|c| if c.is_ascii() { c as i8 } else { b'?' as i8 }).collect();
    }
    if up.contains("8859") || up.contains("LATIN1") {
        return s.chars().map(|c| if (c as u32) <= 0xFF { c as u8 as i8 } else { b'?' as i8 }).collect();
    }
    if matches!(up.as_str(), "WINDOWS-1252" | "CP1252") {
        let mut out = Vec::new();
        for c in s.chars() {
            let mut buf = [0u8; 4];
            let (bytes, _, failed) = encoding_rs::WINDOWS_1252.encode(c.encode_utf8(&mut buf));
            if failed {
                out.push(b'?' as i8);
            } else {
                out.extend(bytes.iter().map(|&b| b as i8));
            }
        }
        return out;
    }
    if let Some(e) = legacy_encoding(charset) {
        // Unmappable characters become '?', as in Java.
        let mut out = Vec::with_capacity(s.len());
        for c in s.chars() {
            let mut buf = [0u8; 4];
            let (bytes, _, failed) = e.encode(c.encode_utf8(&mut buf));
            if failed {
                out.push(b'?' as i8);
            } else {
                out.extend(bytes.iter().map(|&b| b as i8));
            }
        }
        out
    } else {
        s.as_bytes().iter().map(|&b| b as i8).collect()
    }
}

pub(crate) fn string_length(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(s) = peek_str(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Int(u16len(s) as i32))
}

pub(crate) fn string_is_empty(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(s) = peek_str(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Int(i32::from(s.is_empty())))
}

pub(crate) fn string_char_at(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let i = int_of(vm, args[1]);
    if i < 0 {
        return Err(sioobe(vm, format!("String index out of range: {i}")));
    }
    match char_at(&s, i as usize) {
        Some(c) => Ok(JValue::Int(i32::from(c))),
        None => Err(sioobe(vm, format!("String index out of range: {i}"))),
    }
}

pub(crate) fn string_equals(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(s) = peek_str(vm, args[0]) else {
        return Err(npe(vm));
    };
    let t = peek_str(vm, args[1]);
    Ok(JValue::Int(i32::from(t.is_some_and(|t| t == s))))
}

pub(crate) fn string_equals_ignore_case(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let t = jstr(vm, args[1])?;
    Ok(JValue::Int(i32::from(s.to_lowercase() == t.to_lowercase())))
}

pub(crate) fn string_hash_code(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(s) = peek_str(vm, args[0]) else {
        return Err(npe(vm));
    };
    let mut h: i64 = 0;
    for u in s.encode_utf16() {
        h = (h * 31 + i64::from(u)) & 0xFFFF_FFFF;
    }
    Ok(JValue::Int(h as i32))
}

pub(crate) fn string_to_string(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}

pub(crate) fn string_substring(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let begin = int_of(vm, args[1]);
    let end = if args.len() > 2 {
        int_of(vm, args[2])
    } else {
        u16len(&s) as i32
    };
    let v = u16(&s);
    if begin < 0 || end < begin || end as usize > v.len() {
        return Err(sioobe(
            vm,
            format!("begin {begin}, end {end}, length {}", v.len()),
        ));
    }
    Ok(new_str(vm, &u16str(&v[begin as usize..end as usize])))
}

pub(crate) fn string_sub_sequence(vm: &mut Vm, args: &[JValue]) -> R {
    string_substring(vm, args)
}

pub(crate) fn string_concat(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let t = jstr(vm, args[1])?;
    Ok(new_str(vm, &format!("{s}{t}")))
}

pub(crate) fn string_contains(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let t = jstr(vm, args[1])?;
    Ok(JValue::Int(i32::from(s.contains(&t))))
}

pub(crate) fn string_starts_with(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let p = jstr(vm, args[1])?;
    let off = if args.len() > 2 {
        int_of(vm, args[2]).max(0) as usize
    } else {
        0
    };
    let sv = u16(&s);
    let pv = u16(&p);
    Ok(JValue::Int(i32::from(
        off <= sv.len() && sv[off..].starts_with(&pv),
    )))
}

pub(crate) fn string_ends_with(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let p = jstr(vm, args[1])?;
    Ok(JValue::Int(i32::from(s.ends_with(&p))))
}

pub(crate) fn string_index_of_char(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let c = int_of(vm, args[1]) as u16;
    let from = if args.len() > 2 {
        int_of(vm, args[2]).max(0) as usize
    } else {
        0
    };
    let v = u16(&s);
    let idx = v
        .iter()
        .enumerate()
        .skip(from)
        .find(|&(_, &u)| u == c)
        .map(|(i, _)| i);
    Ok(JValue::Int(idx.map_or(-1, |i| i as i32)))
}

pub(crate) fn string_last_index_of_char(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let c = int_of(vm, args[1]) as u16;
    let from = if args.len() > 2 {
        int_of(vm, args[2])
    } else {
        u16len(&s) as i32 - 1
    };
    let v = u16(&s);
    if v.is_empty() {
        return Ok(JValue::Int(-1));
    }
    let mut i = (from.max(0) as usize).min(v.len() - 1);
    let idx = loop {
        if v[i] == c {
            break i;
        }
        if i == 0 {
            break usize::MAX;
        }
        i -= 1;
    };
    Ok(JValue::Int(if idx == usize::MAX { -1 } else { idx as i32 }))
}

pub(crate) fn string_last_index_of_str(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let n = jstr(vm, args[1])?;
    let from = if args.len() > 2 {
        i64::from(int_of(vm, args[2]))
    } else {
        u16len(&s) as i64 - u16len(&n) as i64 + 1
    };
    Ok(JValue::Int(
        u16_last_index_of(&s, &n, from).map_or(-1, |i| i as i32),
    ))
}

fn locale_is_turkish(vm: &Vm, v: JValue) -> bool {
    match payload(vm, v) {
        Some(Native::Str(tag)) => {
            let tag = tag.to_lowercase();
            tag == "tr" || tag.starts_with("tr-") || tag.starts_with("tr_") || tag == "az" || tag.starts_with("az-")
        }
        _ => false,
    }
}

pub(crate) fn string_to_lower(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    if args.len() > 1 && locale_is_turkish(vm, args[1]) {
        let out: String = s.chars().map(|c| match c { 'I' => 'ı', 'İ' => 'i', _ => c }).collect::<String>().to_lowercase();
        return Ok(new_str(vm, &out));
    }
    Ok(new_str(vm, &s.to_lowercase()))
}

pub(crate) fn string_to_upper(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    if args.len() > 1 && locale_is_turkish(vm, args[1]) {
        let out: String = s.chars().map(|c| match c { 'i' => 'İ', 'ı' => 'I', _ => c }).collect::<String>().to_uppercase();
        return Ok(new_str(vm, &out));
    }
    Ok(new_str(vm, &s.to_uppercase()))
}

pub(crate) fn string_trim(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    Ok(new_str(vm, s.trim_matches(|c: char| c <= '\u{20}')))
}

pub(crate) fn string_value_of_int(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(new_str(vm, &int_of(vm, args[0]).to_string()))
}

pub(crate) fn string_value_of_long(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(new_str(vm, &long_of(vm, args[0]).to_string()))
}

pub(crate) fn string_value_of_bool(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(new_str(
        vm,
        if bool_of(vm, args[0]) {
            "true"
        } else {
            "false"
        },
    ))
}

pub(crate) fn string_value_of_char(vm: &mut Vm, args: &[JValue]) -> R {
    let c = int_of(vm, args[0]) as u16;
    Ok(new_str(vm, &u16str(&[c])))
}

pub(crate) fn string_value_of_float(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(new_str(vm, &fmt_f32(float_of(vm, args[0]))))
}

pub(crate) fn string_value_of_double(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(new_str(vm, &fmt_f64(double_of(vm, args[0]))))
}

pub(crate) fn string_value_of_obj(vm: &mut Vm, args: &[JValue]) -> R {
    let s = to_string_of(vm, args[0])?;
    Ok(new_str(vm, &s))
}

pub(crate) fn string_get_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let charset = if args.len() > 1 {
        match payload(vm, args[1]) {
            Some(Native::Str(name)) => name.clone(),
            _ => jstr(vm, args[1])?,
        }
    } else {
        String::new()
    };
    let bytes = encode_bytes(&s, &charset);
    let class = vm
        .ensure_class_by_desc("[B")
        .map_err(nat_fatal)
        .or_else(|_| {
            vm.ensure_class_by_desc("[Ljava/lang/Object;")
                .map_err(nat_fatal)
        })?;
    Ok(JValue::Obj(vm.arena.alloc(
        class,
        Vec::new(),
        Some(Native::Array(ArrayData::Byte(bytes))),
    )))
}

pub(crate) fn string_to_char_array(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let chars = u16(&s);
    let class = vm.ensure_class_by_desc("[C").map_err(nat_fatal)?;
    Ok(JValue::Obj(vm.arena.alloc(
        class,
        Vec::new(),
        Some(Native::Array(ArrayData::Char(chars))),
    )))
}

pub(crate) fn string_get_chars(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let src_begin = int_of(vm, args[1]);
    let src_end = int_of(vm, args[2]);
    let dst_begin = int_of(vm, args[4]);
    let Some(Native::Array(ArrayData::Char(cs))) = payload(vm, args[3]) else {
        return Err(npe(vm));
    };
    let v = u16(&s);
    if src_begin < 0 || src_end < src_begin || src_end as usize > v.len() {
        return Err(sioobe(vm, "String.getChars out of range"));
    }
    let n_copy = (src_end - src_begin) as usize;
    if dst_begin < 0 || (dst_begin as usize) + n_copy > cs.len() {
        return Err(aioobe(vm, dst_begin, cs.len() as i32));
    }
    let Some(n) = payload_mut(vm, args[3]) else {
        return Err(npe(vm));
    };
    match n {
        Native::Array(ArrayData::Char(dst)) => {
            let db = dst_begin as usize;
            dst[db..db + n_copy].copy_from_slice(&v[src_begin as usize..src_end as usize]);
        }
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) fn string_split(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let re_str = jstr(vm, args[1])?;
    let limit = if args.len() > 2 {
        int_of(vm, args[2])
    } else {
        0
    };
    let re = Regex::new(&re_str).map_err(|e| iae(vm, format!("PatternSyntaxException: {e}")))?;
    let parts = split_java(&re, &s, limit);
    str_array(vm, parts)
}

pub(crate) fn str_array(vm: &mut Vm, parts: Vec<String>) -> Result<JValue, NatErr> {
    let class = vm
        .ensure_class_by_desc("[Ljava/lang/String;")
        .map_err(nat_fatal)?;
    let items: Vec<JValue> = parts.iter().map(|p| vm.alloc_string(p)).collect();
    Ok(JValue::Obj(vm.arena.alloc(
        class,
        Vec::new(),
        Some(Native::Array(ArrayData::Obj(items))),
    )))
}

pub(crate) fn string_compare_to(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let t = jstr(vm, args[1])?;
    Ok(JValue::Int(utf16_cmp(&s, &t) as i32))
}

pub(crate) fn string_compare_to_ignore_case(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?.to_lowercase();
    let t = jstr(vm, args[1])?.to_lowercase();
    Ok(JValue::Int(utf16_cmp(&s, &t) as i32))
}

pub(crate) fn string_matches(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let re_str = jstr(vm, args[1])?;
    let re = Regex::new(&format!("\\A(?:{re_str})\\z"))
        .map_err(|e| iae(vm, format!("PatternSyntaxException: {e}")))?;
    Ok(JValue::Int(i32::from(re.is_match(&s).unwrap_or(false))))
}

pub(crate) fn string_replace_chars(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let a = char::from_u32(int_of(vm, args[1]) as u32).unwrap_or('\u{0}');
    let b = char::from_u32(int_of(vm, args[2]) as u32).unwrap_or('\u{0}');
    Ok(new_str(vm, &s.replace(&a.to_string(), &b.to_string())))
}

pub(crate) fn string_replace_seq(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let a = charseq_of(vm, args[1])?;
    let b = charseq_of(vm, args[2])?;
    Ok(new_str(vm, &s.replace(&a, &b)))
}

pub(crate) fn string_intern(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}

pub(crate) fn string_format(vm: &mut Vm, args: &[JValue]) -> R {
    let fmt_off = if args.len() >= 3 { 1 } else { 0 };
    let fmt = jstr(vm, args[fmt_off])?;
    let varargs = args.get(fmt_off + 1).copied();
    let items: Vec<JValue> = match varargs {
        Some(JValue::Obj(id)) => match payload(vm, JValue::Obj(id)) {
            Some(Native::Array(ArrayData::Obj(items))) => items.clone(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    let mut argi = 0usize;
    let mut out = String::new();
    let chars: Vec<char> = fmt.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c != '%' {
            out.push(c);
            i += 1;
            continue;
        }
        i += 1;
        if i >= chars.len() {
            break;
        }
        match chars[i] {
            '%' => {
                out.push('%');
                i += 1;
            }
            'n' => {
                out.push('\n');
                i += 1;
            }
            _ => {
                let mut explicit: Option<usize> = None;
                let mut j = i;
                if chars[j].is_ascii_digit() {
                    let mut k = j;
                    let mut n = String::new();
                    while k < chars.len() && chars[k].is_ascii_digit() {
                        n.push(chars[k]);
                        k += 1;
                    }
                    if chars.get(k) == Some(&'$') {
                        explicit = n.parse::<usize>().ok().map(|n| n.saturating_sub(1));
                        j = k + 1;
                    }
                }
                let mut flags = String::new();
                while j < chars.len() && matches!(chars[j], '-' | '0' | '+' | ' ' | ',' | '(') {
                    flags.push(chars[j]);
                    j += 1;
                }
                let mut width_s = String::new();
                while j < chars.len() && chars[j].is_ascii_digit() {
                    width_s.push(chars[j]);
                    j += 1;
                }
                let mut prec: Option<usize> = None;
                if j < chars.len() && chars[j] == '.' {
                    j += 1;
                    let mut ps = String::new();
                    while j < chars.len() && chars[j].is_ascii_digit() {
                        ps.push(chars[j]);
                        j += 1;
                    }
                    prec = ps.parse().ok();
                }
                if j >= chars.len() {
                    break;
                }
                let conv = chars[j];
                let width: usize = width_s.parse().unwrap_or(0);
                let left = flags.contains('-');
                let zero = flags.contains('0');
                let plus = flags.contains('+');
                let comma = flags.contains(',');
                let idx = explicit.unwrap_or(argi);
                let arg = items.get(idx).copied().unwrap_or(JValue::Null);
                if explicit.is_none() {
                    argi += 1;
                }
                let s = match conv.to_ascii_lowercase() {
                    's' => to_string_of(vm, arg)?,
                    'd' => {
                        let n = long_of(vm, arg);
                        let mut t = if comma {
                            comma_group(n.to_string())
                        } else {
                            n.to_string()
                        };
                        if plus && n >= 0 {
                            t.insert(0, '+');
                        }
                        t
                    }
                    'f' => match prec {
                        Some(p) => format!("{:.p$}", double_of(vm, arg), p = p),
                        None => format!("{:.6}", double_of(vm, arg)),
                    },
                    'x' => format!("{:x}", int_of(vm, arg) as u32),
                    'b' => match payload(vm, arg) {
                        Some(Native::BoolBox(b)) => b.to_string(),
                        Some(Native::Str(s)) => s.eq_ignore_ascii_case("true").to_string(),
                        _ if arg.is_null_ref() => "false".to_string(),
                        _ => "true".to_string(),
                    },
                    'c' => char::from_u32(int_of(vm, arg) as u32)
                        .map(String::from)
                        .unwrap_or_default(),
                    'e' => format!("{:e}", double_of(vm, arg)),
                    'o' => format!("{:o}", int_of(vm, arg) as u32),
                    _ => "?".to_string(),
                };
                if s.len() < width {
                    let pad = width - s.len();
                    let fill = if zero && !left { '0' } else { ' ' };
                    if left {
                        out.push_str(&s);
                        out.extend(std::iter::repeat_n(fill, pad));
                    } else {
                        out.extend(std::iter::repeat_n(fill, pad));
                        out.push_str(&s);
                    }
                } else {
                    out.push_str(&s);
                }
                i = j + 1;
            }
        }
    }
    Ok(new_str(vm, &out))
}

pub(crate) fn string_index_of_str(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let n = jstr(vm, args[1])?;
    let from = if args.len() > 2 {
        int_of(vm, args[2]).max(0) as usize
    } else {
        0
    };
    Ok(JValue::Int(
        u16_index_of(&s, &n, from).map_or(-1, |i| i as i32),
    ))
}

// ---------------------------------------------------------------------------
// misc: String.valueOf(char[]), Integer/Long.signum
// ---------------------------------------------------------------------------

pub(crate) fn string_value_of_chars(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Array(ArrayData::Char(cs))) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(new_str(vm, &u16str(cs)))
}

fn string_offset_by_code_points(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let units: Vec<u16> = s.encode_utf16().collect();
    let mut index = int_of(vm, args[1]);
    let offset = int_of(vm, args[2]);
    if index < 0 || index as usize > units.len() {
        return Err(ioobe(vm, index));
    }
    let is_low = |u: u16| (0xDC00..=0xDFFF).contains(&u);
    let is_high = |u: u16| (0xD800..=0xDBFF).contains(&u);
    if offset > 0 {
        let mut remaining = offset;
        while remaining > 0 {
            if index as usize >= units.len() {
                return Err(ioobe(vm, index));
            }
            let u = units[index as usize];
            index += if is_high(u)
                && (index as usize + 1) < units.len()
                && is_low(units[index as usize + 1])
            {
                2
            } else {
                1
            };
            remaining -= 1;
        }
    } else if offset < 0 {
        let mut remaining = -offset;
        while remaining > 0 {
            if index <= 0 {
                return Err(ioobe(vm, index));
            }
            index -= 1;
            if index > 0 {
                let prev = units[index as usize - 1];
                let cur = units[index as usize];
                if is_high(prev) && is_low(cur) {
                    index -= 1;
                }
            }
            remaining -= 1;
        }
    }
    Ok(JValue::Int(index))
}

/// Native methods for Ljava/lang/String;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Ljava/lang/String;", "offsetByCodePoints", "(II)I", true, string_offset_by_code_points),
    ne!("Ljava/lang/String;", "<init>", "()V", true, string_init),
    ne!(
        "Ljava/lang/String;",
        "<init>",
        "(Ljava/lang/String;)V",
        true,
        string_init_copy
    ),
    ne!(
        "Ljava/lang/String;",
        "<init>",
        "([C)V",
        true,
        string_init_chars
    ),
    ne!(
        "Ljava/lang/String;",
        "<init>",
        "([B)V",
        true,
        string_init_bytes
    ),
    ne!(
        "Ljava/lang/String;",
        "<init>",
        "([BLjava/lang/String;)V",
        true,
        string_init_bytes
    ),
    ne!(
        "Ljava/lang/String;",
        "<init>",
        "([BLjava/nio/charset/Charset;)V",
        true,
        string_init_bytes
    ),
    ne!(
        "Ljava/lang/String;",
        "<init>",
        "([BIILjava/nio/charset/Charset;)V",
        true,
        string_init_bytes_range
    ),
    ne!(
        "Ljava/lang/String;",
        "<init>",
        "([CII)V",
        true,
        string_init_chars_range
    ),
    ne!("Ljava/lang/String;", "length", "()I", true, string_length),
    ne!(
        "Ljava/lang/String;",
        "isEmpty",
        "()Z",
        true,
        string_is_empty
    ),
    ne!("Ljava/lang/String;", "charAt", "(I)C", true, string_char_at),
    ne!(
        "Ljava/lang/String;",
        "equals",
        "(Ljava/lang/Object;)Z",
        true,
        string_equals
    ),
    ne!(
        "Ljava/lang/String;",
        "equalsIgnoreCase",
        "(Ljava/lang/String;)Z",
        true,
        string_equals_ignore_case
    ),
    ne!(
        "Ljava/lang/String;",
        "hashCode",
        "()I",
        true,
        string_hash_code
    ),
    ne!(
        "Ljava/lang/String;",
        "toString",
        "()Ljava/lang/String;",
        true,
        string_to_string
    ),
    ne!(
        "Ljava/lang/String;",
        "substring",
        "(I)Ljava/lang/String;",
        true,
        string_substring
    ),
    ne!(
        "Ljava/lang/String;",
        "substring",
        "(II)Ljava/lang/String;",
        true,
        string_substring
    ),
    ne!(
        "Ljava/lang/String;",
        "subSequence",
        "(II)Ljava/lang/CharSequence;",
        true,
        string_sub_sequence
    ),
    ne!(
        "Ljava/lang/String;",
        "concat",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        string_concat
    ),
    ne!(
        "Ljava/lang/String;",
        "contains",
        "(Ljava/lang/CharSequence;)Z",
        true,
        string_contains
    ),
    ne!(
        "Ljava/lang/String;",
        "startsWith",
        "(Ljava/lang/String;)Z",
        true,
        string_starts_with
    ),
    ne!(
        "Ljava/lang/String;",
        "startsWith",
        "(Ljava/lang/String;I)Z",
        true,
        string_starts_with
    ),
    ne!(
        "Ljava/lang/String;",
        "endsWith",
        "(Ljava/lang/String;)Z",
        true,
        string_ends_with
    ),
    ne!(
        "Ljava/lang/String;",
        "indexOf",
        "(I)I",
        true,
        string_index_of_char
    ),
    ne!(
        "Ljava/lang/String;",
        "indexOf",
        "(II)I",
        true,
        string_index_of_char
    ),
    ne!(
        "Ljava/lang/String;",
        "indexOf",
        "(Ljava/lang/String;)I",
        true,
        string_index_of_str
    ),
    ne!(
        "Ljava/lang/String;",
        "indexOf",
        "(Ljava/lang/String;I)I",
        true,
        string_index_of_str
    ),
    ne!(
        "Ljava/lang/String;",
        "lastIndexOf",
        "(I)I",
        true,
        string_last_index_of_char
    ),
    ne!(
        "Ljava/lang/String;",
        "lastIndexOf",
        "(II)I",
        true,
        string_last_index_of_char
    ),
    ne!(
        "Ljava/lang/String;",
        "lastIndexOf",
        "(Ljava/lang/String;)I",
        true,
        string_last_index_of_str
    ),
    ne!(
        "Ljava/lang/String;",
        "lastIndexOf",
        "(Ljava/lang/String;I)I",
        true,
        string_last_index_of_str
    ),
    ne!(
        "Ljava/lang/String;",
        "toLowerCase",
        "()Ljava/lang/String;",
        true,
        string_to_lower
    ),
    ne!(
        "Ljava/lang/String;",
        "toLowerCase",
        "(Ljava/util/Locale;)Ljava/lang/String;",
        true,
        string_to_lower
    ),
    ne!(
        "Ljava/lang/String;",
        "toUpperCase",
        "()Ljava/lang/String;",
        true,
        string_to_upper
    ),
    ne!(
        "Ljava/lang/String;",
        "toUpperCase",
        "(Ljava/util/Locale;)Ljava/lang/String;",
        true,
        string_to_upper
    ),
    ne!(
        "Ljava/lang/String;",
        "trim",
        "()Ljava/lang/String;",
        true,
        string_trim
    ),
    ne!(
        "Ljava/lang/String;",
        "getBytes",
        "()[B",
        true,
        string_get_bytes
    ),
    ne!(
        "Ljava/lang/String;",
        "getBytes",
        "(Ljava/lang/String;)[B",
        true,
        string_get_bytes
    ),
    ne!(
        "Ljava/lang/String;",
        "getBytes",
        "(Ljava/nio/charset/Charset;)[B",
        true,
        string_get_bytes
    ),
    ne!(
        "Ljava/lang/String;",
        "toCharArray",
        "()[C",
        true,
        string_to_char_array
    ),
    ne!(
        "Ljava/lang/String;",
        "getChars",
        "(II[CI)V",
        true,
        string_get_chars
    ),
    ne!(
        "Ljava/lang/String;",
        "split",
        "(Ljava/lang/String;)[Ljava/lang/String;",
        true,
        string_split
    ),
    ne!(
        "Ljava/lang/String;",
        "split",
        "(Ljava/lang/String;I)[Ljava/lang/String;",
        true,
        string_split
    ),
    ne!(
        "Ljava/lang/String;",
        "matches",
        "(Ljava/lang/String;)Z",
        true,
        string_matches
    ),
    ne!(
        "Ljava/lang/String;",
        "replace",
        "(CC)Ljava/lang/String;",
        true,
        string_replace_chars
    ),
    ne!(
        "Ljava/lang/String;",
        "replace",
        "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Ljava/lang/String;",
        true,
        string_replace_seq
    ),
    ne!(
        "Ljava/lang/String;",
        "compareTo",
        "(Ljava/lang/String;)I",
        true,
        string_compare_to
    ),
    ne!(
        "Ljava/lang/String;",
        "compareTo",
        "(Ljava/lang/Object;)I",
        true,
        string_compare_to
    ),
    ne!(
        "Ljava/lang/String;",
        "compareToIgnoreCase",
        "(Ljava/lang/String;)I",
        true,
        string_compare_to_ignore_case
    ),
    ne!(
        "Ljava/lang/String;",
        "intern",
        "()Ljava/lang/String;",
        true,
        string_intern
    ),
    ne!(
        "Ljava/lang/String;",
        "valueOf",
        "(I)Ljava/lang/String;",
        false,
        string_value_of_int
    ),
    ne!(
        "Ljava/lang/String;",
        "valueOf",
        "(J)Ljava/lang/String;",
        false,
        string_value_of_long
    ),
    ne!(
        "Ljava/lang/String;",
        "valueOf",
        "(Z)Ljava/lang/String;",
        false,
        string_value_of_bool
    ),
    ne!(
        "Ljava/lang/String;",
        "valueOf",
        "(C)Ljava/lang/String;",
        false,
        string_value_of_char
    ),
    ne!(
        "Ljava/lang/String;",
        "valueOf",
        "(F)Ljava/lang/String;",
        false,
        string_value_of_float
    ),
    ne!(
        "Ljava/lang/String;",
        "valueOf",
        "(D)Ljava/lang/String;",
        false,
        string_value_of_double
    ),
    ne!(
        "Ljava/lang/String;",
        "valueOf",
        "(Ljava/lang/Object;)Ljava/lang/String;",
        false,
        string_value_of_obj
    ),
    ne!(
        "Ljava/lang/String;",
        "valueOf",
        "([C)Ljava/lang/String;",
        false,
        string_value_of_chars
    ),
    ne!(
        "Ljava/lang/String;",
        "format",
        "(Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/String;",
        false,
        string_format
    ),
    ne!(
        "Ljava/lang/String;",
        "format",
        "(Ljava/util/Locale;Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/String;",
        false,
        string_format
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_charsets_round_trip() {
        let gbk = encode_bytes("漫画a", "GBK");
        assert_eq!(gbk, [0xC2u8, 0xFE, 0xBB, 0xAD, b'a'].map(|b| b as i8));
        assert_eq!(decode_bytes(&gbk, "gb2312"), "漫画a");
        assert_eq!(decode_bytes(&encode_bytes("漫畫", "Big5"), "Big5"), "漫畫");
        assert_eq!(encode_bytes("\u{1F600}", "GBK"), [b'?' as i8]);
        assert_eq!(encode_bytes("漫", "UTF-8").len(), 3);
        assert_eq!(normalize_charset("GBK").as_deref(), Some("GBK"));
        assert_eq!(normalize_charset("US-ASCII").as_deref(), Some("US-ASCII"));
        assert_eq!(normalize_charset("nope"), None);
    }

    #[test]
    fn html_charset_comes_from_meta() {
        let body: Vec<u8> = encode_bytes("<meta charset=\"gbk\"><p>漫画", "GBK")
            .into_iter()
            .map(|b| b as u8)
            .collect();
        assert!(decode_html(&body, None).ends_with("漫画"));
        assert!(decode_html("<meta charset=utf-8>漫画".as_bytes(), None).ends_with("漫画"));
        assert_eq!(decode_html(b"\xFF\xFE<\0a\0>\0", None), "<a>");
        assert_eq!(decode_html(b"\xFE\xFF\0<\0a\0>", Some("GBK")), "<a>");
        assert_eq!(decode_html(b"\xEF\xBB\xBF<a>", None), "<a>");
        assert_eq!(decode_body(&[0xC2, 0xFE], Some("text/html; charset=GBK")), "漫");
    }
}
