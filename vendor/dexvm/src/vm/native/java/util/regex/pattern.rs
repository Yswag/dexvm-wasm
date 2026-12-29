//! java.util.regex.Pattern host shims.

use crate::vm::native::*;

// java.util.regex.Pattern / Matcher
// ---------------------------------------------------------------------------

const COMMENTS: i32 = 4;
const CASE_INSENSITIVE: i32 = 2;
const MULTILINE: i32 = 8;
const LITERAL: i32 = 16;
const DOTALL: i32 = 32;

/// Compiles Java pattern syntax: `\\Q...\\E` quotes, and `Pattern` flags.
pub(crate) fn compile(vm: &mut Vm, source: &str, flags: i32) -> Result<Regex, NatErr> {
    let mut pattern = String::new();
    for (flag, letter) in [
        (CASE_INSENSITIVE, 'i'),
        (MULTILINE, 'm'),
        (DOTALL, 's'),
        (COMMENTS, 'x'),
    ] {
        if flags & flag != 0 {
            pattern.push(letter);
        }
    }
    if !pattern.is_empty() {
        pattern = format!("(?{pattern})");
    }
    if flags & LITERAL != 0 {
        pattern.push_str(&fancy_regex::escape(source));
    } else {
        push_unquoted(&mut pattern, source);
    }
    Regex::new(&pattern).map_err(|e| {
        let message = format!("{e} near index 0\n{source}");
        let error = "Ljava/util/regex/PatternSyntaxException;";
        NatErr::Throw(vm.throwable_of(error, message))
    })
}

/// `compile` without flags; `None` for a pattern with a syntax error.
#[cfg(feature = "jsoup")]
pub(crate) fn compile_plain(source: &str) -> Option<Regex> {
    let mut pattern = String::new();
    push_unquoted(&mut pattern, source);
    Regex::new(&pattern).ok()
}

fn push_unquoted(out: &mut String, source: &str) {
    let mut rest = source;
    while let Some(at) = rest.find('\\') {
        let end = at + 1 + rest[at + 1..].chars().next().map_or(0, char::len_utf8);
        out.push_str(&rest[..at]);
        if &rest[at..end] == "\\Q" {
            let quoted = &rest[end..];
            let close = quoted.find("\\E").unwrap_or(quoted.len());
            out.push_str(&fancy_regex::escape(&quoted[..close]));
            rest = quoted.get(close + 2..).unwrap_or("");
        } else {
            out.push_str(&rest[at..end]);
            rest = &rest[end..];
        }
    }
    out.push_str(rest);
}

/// `Pattern.quote` / `Regex.escape`.
pub(crate) fn quote(text: &str) -> String {
    format!("\\Q{}\\E", text.replace("\\E", "\\E\\\\E\\Q"))
}

pub(crate) fn pattern_init(vm: &mut Vm, args: &[JValue]) -> R {
    let src = jstr(vm, args[1])?;
    let flags = args.get(2).map_or(0, |flags| int_of(vm, *flags));
    let re = compile(vm, &src, flags)?;
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::Pattern {
            re: dst,
            source: dst_src,
        } => {
            *dst = re;
            *dst_src = src;
        }
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) fn pattern_init_flags(vm: &mut Vm, args: &[JValue]) -> R {
    pattern_init(vm, args)
}

pub(crate) fn pattern_matcher(vm: &mut Vm, args: &[JValue]) -> R {
    let (re, _src) = match payload(vm, args[0]) {
        Some(Native::Pattern { re, source }) => (re.clone(), source.clone()),
        _ => return Err(npe(vm)),
    };
    let text = charseq_of(vm, args[1])?;
    alloc(
        vm,
        "Ljava/util/regex/Matcher;",
        Native::Matcher(MatcherState {
            pattern: re,
            text,
            pos: 0,
            last: None,
            groups: Vec::new(),
        }),
    )
}

pub(crate) fn pattern_matches_static(vm: &mut Vm, args: &[JValue]) -> R {
    let re_str = jstr(vm, args[0])?;
    let input = charseq_of(vm, args[1])?;
    let re = compile(vm, &re_str, 0)?;
    let full = re
        .find(&input)
        .ok()
        .flatten()
        .is_some_and(|m| m.start() == 0 && m.end() == input.len());
    Ok(JValue::Int(i32::from(full)))
}

pub(crate) fn pattern_compile(vm: &mut Vm, args: &[JValue]) -> R {
    let src = jstr(vm, args[0])?;
    let flags = args.get(1).map_or(0, |flags| int_of(vm, *flags));
    let re = compile(vm, &src, flags)?;
    alloc(
        vm,
        "Ljava/util/regex/Pattern;",
        Native::Pattern { re, source: src },
    )
}

pub(crate) fn pattern_compile_flags(vm: &mut Vm, args: &[JValue]) -> R {
    pattern_compile(vm, args)
}

pub(crate) fn pattern_source(vm: &mut Vm, args: &[JValue]) -> R {
    let src = match payload(vm, args[0]) {
        Some(Native::Pattern { source, .. }) => source.clone(),
        _ => return Err(npe(vm)),
    };
    Ok(new_str(vm, &src))
}

pub(crate) fn pattern_flags(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(0))
}

pub(crate) fn pattern_split_seq(vm: &mut Vm, args: &[JValue]) -> R {
    let (re, _src) = match payload(vm, args[0]) {
        Some(Native::Pattern { re, source }) => (re.clone(), source.clone()),
        _ => return Err(npe(vm)),
    };
    let text = charseq_of(vm, args[1])?;
    str_array(vm, split_java(&re, &text, 0))
}

pub(crate) fn pattern_split_seq_limit(vm: &mut Vm, args: &[JValue]) -> R {
    let (re, _src) = match payload(vm, args[0]) {
        Some(Native::Pattern { re, source }) => (re.clone(), source.clone()),
        _ => return Err(npe(vm)),
    };
    let text = charseq_of(vm, args[1])?;
    let limit = int_of(vm, args[2]);
    str_array(vm, split_java(&re, &text, limit))
}

pub(crate) fn pattern_quote(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    Ok(new_str(vm, &quote(&s)))
}

/// Native methods for Ljava/util/regex/Pattern;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!(
        "Ljava/util/regex/Pattern;",
        "<init>",
        "(Ljava/lang/String;)V",
        true,
        pattern_init
    ),
    ne!(
        "Ljava/util/regex/Pattern;",
        "<init>",
        "(Ljava/lang/String;I)V",
        true,
        pattern_init_flags
    ),
    ne!(
        "Ljava/util/regex/Pattern;",
        "matcher",
        "(Ljava/lang/CharSequence;)Ljava/util/regex/Matcher;",
        true,
        pattern_matcher
    ),
    ne!(
        "Ljava/util/regex/Pattern;",
        "matches",
        "(Ljava/lang/String;Ljava/lang/CharSequence;)Z",
        false,
        pattern_matches_static
    ),
    ne!(
        "Ljava/util/regex/Pattern;",
        "compile",
        "(Ljava/lang/String;)Ljava/util/regex/Pattern;",
        false,
        pattern_compile
    ),
    ne!(
        "Ljava/util/regex/Pattern;",
        "compile",
        "(Ljava/lang/String;I)Ljava/util/regex/Pattern;",
        false,
        pattern_compile_flags
    ),
    ne!(
        "Ljava/util/regex/Pattern;",
        "pattern",
        "()Ljava/lang/String;",
        true,
        pattern_source
    ),
    ne!(
        "Ljava/util/regex/Pattern;",
        "toString",
        "()Ljava/lang/String;",
        true,
        pattern_source
    ),
    ne!(
        "Ljava/util/regex/Pattern;",
        "flags",
        "()I",
        true,
        pattern_flags
    ),
    ne!(
        "Ljava/util/regex/Pattern;",
        "split",
        "(Ljava/lang/CharSequence;)[Ljava/lang/String;",
        true,
        pattern_split_seq
    ),
    ne!(
        "Ljava/util/regex/Pattern;",
        "split",
        "(Ljava/lang/CharSequence;I)[Ljava/lang/String;",
        true,
        pattern_split_seq_limit
    ),
    ne!(
        "Ljava/util/regex/Pattern;",
        "quote",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        pattern_quote
    ),
];
