//! org.jsoup host shims on top of dom_query.

use super::*;
use dom_query::{Document, Matcher, NodeId, NodeRef, Selection};

mod xml;

use crate::vm::object::JsoupDocRef;

// ---------------------------------------------------------------------------
// org.jsoup on top of dom_query (mirrors rakuyuki html_element.rs)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// org.jsoup on top of dom_query (mirrors rakuyomi's html_element.rs)
// ---------------------------------------------------------------------------

fn select_selector(selector: &str) -> Option<Matcher> {
    // wasm: rewrite literal `[attr~=lit]` to `[attr*="lit"]` since jsoup's `~=`
    // is a regex match (substring search), not CSS whitespace-word match.
    let rewritten = rewrite_literal_attr_regex(selector);
    // wasm: jsoup class selectors match class tokens case-insensitively.
    let class_rewritten = rewrite_class_selectors(&rewritten);
    Matcher::new(&normalize_attr_values(&normalize_contains(&class_rewritten))).ok()
}

/// wasm: Rewrites CSS class tokens (`.foo`) to `[class~="foo" i]` so dom_query
/// matches class names case-insensitively like jsoup. Pseudo arguments that
/// take regex/text (where a dot must stay literal) are left untouched.
fn rewrite_class_selectors(selector: &str) -> String {
    if !selector.contains('.') {
        return selector.to_string();
    }
    let s = selector;
    let mut out = String::with_capacity(s.len() + 16);
    let mut i = 0usize;
    let mut brackets = 0i32;
    let mut quote: Option<char> = None;
    while i < s.len() {
        let ch = s[i..].chars().next().unwrap();
        if let Some(q) = quote {
            out.push(ch);
            i += ch.len_utf8();
            if ch == '\\' && i < s.len() {
                let escaped = s[i..].chars().next().unwrap();
                out.push(escaped);
                i += escaped.len_utf8();
                continue;
            }
            if ch == q {
                quote = None;
            }
            continue;
        }
        if ch == '\\' {
            out.push(ch);
            i += ch.len_utf8();
            if i < s.len() {
                let escaped = s[i..].chars().next().unwrap();
                out.push(escaped);
                i += escaped.len_utf8();
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                out.push(ch);
                i += ch.len_utf8();
            }
            '[' => {
                brackets += 1;
                out.push(ch);
                i += ch.len_utf8();
            }
            ']' => {
                brackets -= 1;
                out.push(ch);
                i += ch.len_utf8();
            }
            ':' if brackets <= 0 => {
                if let Some(end) = skip_text_pseudo(s, i) {
                    out.push_str(&s[i..end]);
                    i = end;
                    continue;
                }
                out.push(ch);
                i += ch.len_utf8();
            }
            '.' if brackets <= 0 => {
                let mut j = i + 1;
                let mut raw = String::new();
                while j < s.len() {
                    let c = s[j..].chars().next().unwrap();
                    if c == '\\' {
                        raw.push(c);
                        j += c.len_utf8();
                        if j < s.len() {
                            let escaped = s[j..].chars().next().unwrap();
                            raw.push(escaped);
                            j += escaped.len_utf8();
                        }
                        continue;
                    }
                    if c.is_alphanumeric() || c == '-' || c == '_' || (c as u32) >= 0x80 {
                        raw.push(c);
                        j += c.len_utf8();
                    } else {
                        break;
                    }
                }
                if !raw.is_empty() && !raw.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    out.push_str("[class~=\"");
                    out.push_str(&raw);
                    out.push_str("\" i]");
                    i = j;
                } else {
                    out.push('.');
                    i += 1;
                }
            }
            _ => {
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

/// If `s[pos]` is a `:` introducing a pseudo whose argument can contain dots
/// that are not class selectors, returns the index just past its `)`.
fn skip_text_pseudo(s: &str, pos: usize) -> Option<usize> {
    if !s[pos..].starts_with(':') {
        return None;
    }
    let rest = &s[pos + 1..];
    for name in [
        "matchesown",
        "matches",
        "containsown",
        "containsdata",
        "contains",
        "has-text",
    ] {
        if rest.len() > name.len()
            && rest.as_bytes()[..name.len()].eq_ignore_ascii_case(name.as_bytes())
            && rest.as_bytes()[name.len()] == b'('
        {
            let open = pos + 1 + name.len();
            let track_quotes = name.starts_with("contains") || name == "has-text";
            let close = find_paren_close(s, open, track_quotes)?;
            return Some(close + 1);
        }
    }
    None
}

/// wasm: In jsoup, `[attr~=regex]` tests whether `attr` matches `regex`
/// anywhere (Matcher.find). Standard CSS treats `~=` as a whitespace-separated
/// word match, which breaks selectors like `section[x-data~=scroll] > img`.
/// When `regex` has no regex metacharacters, rewrite `[attr~=lit]` to
/// `[attr*="lit"]` so the CSS engine handles it natively in any position.
fn is_plain_regex_literal(pat: &str) -> bool {
    !pat.is_empty()
        && !pat.chars().any(|c| {
            matches!(
                c,
                '.' | '^' | '$' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '\\'
            )
        })
}

fn unquote_attr_val(v: &str) -> &str {
    let t = v.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        &t[1..t.len() - 1]
    } else {
        t
    }
}

fn rewrite_literal_attr_regex(selector: &str) -> String {
    if !selector.contains("~=") {
        return selector.to_string();
    }
    let mut out = String::with_capacity(selector.len() + 4);
    let bytes = selector.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(rel_end) = selector[i + 1..].find(']') {
                let end = i + 1 + rel_end;
                let frag = &selector[i + 1..end];
                if let Some(op) = frag.find("~=") {
                    let attr = frag[..op].trim();
                    let raw_val = &frag[op + 2..];
                    let val = unquote_attr_val(raw_val);
                    if !attr.is_empty() && is_plain_regex_literal(val) {
                        out.push('[');
                        out.push_str(attr);
                        out.push_str("*=\"");
                        out.push_str(val);
                        out.push_str("\"]");
                        i = end + 1;
                        continue;
                    }
                }
                out.push_str(&selector[i..=end]);
                i = end + 1;
                continue;
            }
        }
        let ch = selector[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// wasm: Handle non-literal jsoup `[attr~=regex]` selectors by splitting at the
/// segment containing `[attr~=regex]`, selecting with `[attr]`, filtering by
/// `fancy_regex::Regex::is_match`, and continuing with any trailing combinator.
fn split_attr_regex(selector: &str) -> Option<(String, String, String, Option<String>)> {
    let bytes = selector.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            let rel_end = selector[i + 1..].find(']')?;
            let end = i + 1 + rel_end;
            let frag = &selector[i + 1..end];
            if let Some(op) = frag.find("~=") {
                let attr = frag[..op].trim().to_string();
                let pat = unquote_attr_val(&frag[op + 2..]).to_string();
                // Find the end of the compound selector containing this `[...]`.
                let mut seg_end = end + 1;
                let mut bracket_depth = 0usize;
                let mut paren_depth = 0usize;
                for (off, ch) in selector[end + 1..].char_indices() {
                    match ch {
                        '[' => bracket_depth += 1,
                        ']' => bracket_depth = bracket_depth.saturating_sub(1),
                        '(' => paren_depth += 1,
                        ')' => paren_depth = paren_depth.saturating_sub(1),
                        ' ' | '\t' | '\n' | '\r' | '>' | '+' | '~'
                            if bracket_depth == 0 && paren_depth == 0 =>
                        {
                            seg_end = end + 1 + off;
                            break;
                        }
                        _ => {}
                    }
                    seg_end = end + 1 + off + ch.len_utf8();
                }
                let mut left = String::with_capacity(seg_end);
                left.push_str(&selector[..i]);
                left.push('[');
                left.push_str(&attr);
                left.push(']');
                left.push_str(&selector[end + 1..seg_end]);
                let rest = selector[seg_end..].trim();
                let tail = if rest.is_empty() {
                    None
                } else {
                    Some(rest.to_string())
                };
                return Some((left, attr, pat, tail));
            }
            i = end + 1;
            continue;
        }
        let ch = selector[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }
    None
}

/// Quote unquoted attribute values inside `[...]` so dom_query accepts the
/// lenient jsoup syntax (e.g. `a[href*=/truyen/]` -> `a[href*="/truyen/"]`).
fn normalize_attr_values(selector: &str) -> String {
    let mut out = String::with_capacity(selector.len());
    let char_indices: Vec<(usize, char)> = selector.char_indices().collect();
    let mut i = 0;
    while i < char_indices.len() {
        if char_indices[i].1 == '[' {
            let start = i;
            i += 1;
            while i < char_indices.len() && char_indices[i].1 != ']' {
                i += 1;
            }
            let end = i;
            let start_byte = char_indices[start].0;
            let end_byte = if end < char_indices.len() {
                char_indices[end].0
            } else {
                selector.len()
            };
            let frag = &selector[start_byte + 1..end_byte];
            if let Some(eq) = frag.find('=') {
                let value = &frag[eq + 1..];
                let unquoted =
                    !value.trim_start().starts_with('"') && !value.trim_start().starts_with('\'');
                if unquoted {
                    out.push('[');
                    out.push_str(&frag[..eq + 1]);
                    out.push('"');
                    out.push_str(value);
                    out.push('"');
                    out.push(']');
                    i += 1;
                    continue;
                }
            }
            out.push_str(&selector[start_byte..=end_byte.min(selector.len() - 1)]);
            i += 1;
            continue;
        }
        out.push(char_indices[i].1);
        i += 1;
    }
    out
}

/// jsoup `:contains(...)` is not W3C; quote the argument inside `:contains`.
fn normalize_contains(selector: &str) -> String {
    let mut out = String::with_capacity(selector.len());
    let chars: Vec<char> = selector.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i..].starts_with(&[':', 'c', 'o', 'n', 't', 'a', 'i', 'n', 's', '(']) {
            out.push_str(":contains(");
            i += 10;
            let mut inner = String::new();
            let mut depth = 1;
            while i < chars.len() && depth > 0 {
                let c = chars[i];
                if c == '(' {
                    depth += 1;
                } else if c == ')' {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                inner.push(c);
                i += 1;
            }
            let inner_trim = inner.trim();
            if inner_trim.starts_with('"') && inner_trim.ends_with('"') {
                out.push_str(inner_trim);
            } else {
                out.push('"');
                out.push_str(inner_trim);
                out.push('"');
            }
            out.push(')');
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn node_ref_of<'a>(doc: &'a Document, id: NodeId) -> NodeRef<'a> {
    NodeRef::new(id, &doc.tree)
}

/// Attribute name as jsoup sees it (preserving XML's original case).
fn attr_display_name(attr: &dom_query::Attr) -> String {
    if let Some(prefix) = attr.name.prefix.as_ref() {
        let p: &str = prefix;
        if let Some(original) = p.strip_prefix(xml::XML_ORIG_NAME_MARK) {
            return original.to_string();
        }
    }
    let local: &str = attr.name.local.as_ref();
    local.to_string()
}

/// jsoup Element.tagName() / nodeName(): HTML tag names are lowercase, XML
/// parser preserves the original case (stored in the QualName prefix marker).
fn element_display_name(node: NodeRef) -> String {
    if let Some(q) = node.qual_name_ref() {
        if let Some(prefix) = q.prefix.as_ref() {
            let p: &str = prefix;
            if let Some(original) = p.strip_prefix(xml::XML_ORIG_NAME_MARK) {
                return original.to_string();
            }
        }
        let local: &str = q.local.as_ref();
        return local.to_string();
    }
    String::new()
}

/// Case-insensitive jsoup attribute lookup (HTML attrs are lowercased by
/// html5ever; XML attrs keep original case only in the display prefix).
fn attr_value_ci(node: NodeRef, name: &str) -> Option<String> {
    if let Some(v) = node.attr(name) {
        return Some(v.to_string());
    }
    let lower = name.to_ascii_lowercase();
    if lower != name {
        if let Some(v) = node.attr(&lower) {
            return Some(v.to_string());
        }
    }
    for attr in node.attrs() {
        let display = attr_display_name(&attr);
        let local: &str = attr.name.local.as_ref();
        if display.eq_ignore_ascii_case(name) || local.eq_ignore_ascii_case(name) {
            let value: &str = attr.value.as_ref();
            return Some(value.to_string());
        }
    }
    None
}

fn has_attr_ci(node: NodeRef, name: &str) -> bool {
    attr_value_ci(node, name).is_some()
}

fn split_abs_prefix(name: &str) -> Option<&str> {
    if name.len() >= 4 && name.as_bytes()[..4].eq_ignore_ascii_case(b"abs:") {
        Some(&name[4..])
    } else {
        None
    }
}

fn node_has_attr_jsoup(doc: &JsoupDocRef, node: NodeRef, name: &str) -> bool {
    if let Some(rest) = split_abs_prefix(name) {
        if has_attr_ci(node, rest) {
            let raw = attr_value_ci(node, rest).unwrap_or_default();
            if !jsoup_abs_attr(doc, &raw).is_empty() {
                return true;
            }
        }
    }
    has_attr_ci(node, name)
}

fn element_attr_resolved(doc: &JsoupDocRef, node: NodeRef, name: &str) -> String {
    let literal = attr_value_ci(node, name).unwrap_or_default();
    if !literal.is_empty() {
        return literal;
    }
    if let Some(rest) = split_abs_prefix(name) {
        if let Some(raw) = attr_value_ci(node, rest) {
            return jsoup_abs_attr(doc, &raw);
        }
    }
    literal
}

#[derive(Clone, Copy)]
enum RelComb {
    Descendant,
    Child,
    Adjacent,
    Sibling,
}

struct RelativeStep<'a> {
    first: &'a str,
    next: Option<(RelComb, &'a str)>,
}

fn split_relative_step(s: &str) -> Option<RelativeStep<'_>> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let mut i = 0usize;
    let mut brackets = 0i32;
    let mut parens = 0i32;
    let mut quote: Option<char> = None;
    while i < s.len() {
        let ch = s[i..].chars().next().unwrap();
        if let Some(q) = quote {
            if ch == '\\' {
                i += ch.len_utf8();
                if i < s.len() {
                    i += s[i..].chars().next().unwrap().len_utf8();
                }
                continue;
            }
            if ch == q {
                quote = None;
            }
            i += ch.len_utf8();
            continue;
        }
        if ch == '\\' {
            i += ch.len_utf8();
            if i < s.len() {
                i += s[i..].chars().next().unwrap().len_utf8();
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                i += ch.len_utf8();
                continue;
            }
            '[' => brackets += 1,
            ']' => brackets -= 1,
            '(' => parens += 1,
            ')' => parens -= 1,
            _ => {}
        }
        if brackets <= 0 && parens <= 0 {
            if ch.is_whitespace() {
                let ws_start = i;
                let mut j = i;
                while j < s.len() && s[j..].chars().next().unwrap().is_whitespace() {
                    j += s[j..].chars().next().unwrap().len_utf8();
                }
                if j >= s.len() {
                    break;
                }
                let next = s[j..].chars().next().unwrap();
                if matches!(next, '>' | '+' | '~') {
                    let comb = match next {
                        '>' => RelComb::Child,
                        '+' => RelComb::Adjacent,
                        _ => RelComb::Sibling,
                    };
                    let mut k = j + next.len_utf8();
                    while k < s.len() && s[k..].chars().next().unwrap().is_whitespace() {
                        k += s[k..].chars().next().unwrap().len_utf8();
                    }
                    return Some(RelativeStep {
                        first: &s[..ws_start],
                        next: Some((comb, &s[k..])),
                    });
                }
                return Some(RelativeStep {
                    first: &s[..ws_start],
                    next: Some((RelComb::Descendant, &s[j..])),
                });
            }
            if matches!(ch, '>' | '+' | '~') {
                let comb = match ch {
                    '>' => RelComb::Child,
                    '+' => RelComb::Adjacent,
                    _ => RelComb::Sibling,
                };
                let mut k = i + ch.len_utf8();
                while k < s.len() && s[k..].chars().next().unwrap().is_whitespace() {
                    k += s[k..].chars().next().unwrap().len_utf8();
                }
                return Some(RelativeStep {
                    first: &s[..i],
                    next: Some((comb, &s[k..])),
                });
            }
        }
        i += ch.len_utf8();
    }
    Some(RelativeStep {
        first: s,
        next: None,
    })
}

fn resolve_relative(
    doc: &Document,
    anchor: NodeRef,
    comb: RelComb,
    chain: &str,
) -> Vec<NodeId> {
    let Some(step) = split_relative_step(chain) else {
        return Vec::new();
    };
    if step.first.is_empty() {
        return Vec::new();
    }
    let candidates: Vec<NodeRef> = match comb {
        RelComb::Child => anchor.element_children(),
        RelComb::Descendant => anchor
            .descendants()
            .into_iter()
            .filter(|n| n.is_element())
            .collect(),
        RelComb::Adjacent => anchor.next_element_sibling().into_iter().collect(),
        RelComb::Sibling => {
            let mut out = Vec::new();
            let mut cur = anchor.next_element_sibling();
            while let Some(n) = cur {
                out.push(n);
                cur = n.next_element_sibling();
            }
            out
        }
    };
    let mut out = Vec::new();
    for cand in candidates {
        if !node_matches_selector(doc, cand, step.first) {
            continue;
        }
        match step.next {
            None => {
                if !out.contains(&cand.id) {
                    out.push(cand.id);
                }
            }
            Some((next_comb, next_chain)) => {
                for id in resolve_relative(doc, cand, next_comb, next_chain) {
                    if !out.contains(&id) {
                        out.push(id);
                    }
                }
            }
        }
    }
    out
}

/// wasm: jsoup accepts selectors relative to an element (`container.select("> ul")`,
/// `select("+ p")`, `select("~ div")`, and chains like `select("> a b")`).
/// dom_query rejects a leading combinator, so resolve relative chains ourselves.
fn select_relative_matches(doc: &Document, root: NodeRef, selector: &str) -> Option<Vec<NodeId>> {
    let s = selector.trim_start();
    let comb = match s.chars().next()? {
        '>' => RelComb::Child,
        '+' => RelComb::Adjacent,
        '~' => RelComb::Sibling,
        _ => return None,
    };
    let rest = s[1..].trim_start();
    if rest.is_empty() {
        return Some(Vec::new());
    }
    Some(resolve_relative(doc, root, comb, rest))
}

/// wasm: which text a jsoup `:contains*` pseudo-class looks at.
#[derive(Clone, Copy)]
enum ContainsKind {
    /// `:contains` / `:containsData`: the element and its descendants.
    All,
    /// `:containsOwn`: only the element's direct text nodes.
    Own,
}

/// jsoup compares `:contains*` text lowercased and with whitespace collapsed.
fn normalize_text(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

fn node_text_contains(node: &NodeRef, kind: ContainsKind, needle: &str) -> bool {
    let text = match kind {
        // dom_query's text() includes raw <script>/<style> contents, needed by :containsData.
        ContainsKind::All => node.text().to_string(),
        ContainsKind::Own => soup_own_text(*node),
    };
    normalize_text(&text).contains(needle)
}

struct PseudoCall {
    start: usize,
    end: usize,
    name: &'static str,
    arg: String,
}

const PSEUDO_NAMES: &[&str] = &[
    "containsdata",
    "containsown",
    "contains",
    "matchesown",
    "matches",
    "eq",
    "lt",
    "gt",
];

/// Finds the closing `)` matching the `(` at `open`. Escapes and regex
/// character classes are skipped; quotes are only tracked for contains-style
/// arguments (regexes commonly contain unmatched apostrophes).
fn find_paren_close(s: &str, open: usize, track_quotes: bool) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 1i32;
    let mut i = open + 1;
    let mut quote: Option<u8> = None;
    let mut in_class = false;
    let track_class = !track_quotes;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 1;
                if i < bytes.len() {
                    i += s[i..].chars().next()?.len_utf8();
                }
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'\\' {
            i += 1;
            if i < bytes.len() {
                i += s[i..].chars().next()?.len_utf8();
            }
            continue;
        }
        if in_class {
            if b == b']' {
                in_class = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' if track_quotes => {
                quote = Some(b);
                i += 1;
            }
            b'[' if track_class => {
                in_class = true;
                i += 1;
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
                i += 1;
            }
            _ => {
                i += s[i..].chars().next()?.len_utf8();
            }
        }
    }
    None
}

fn find_first_pseudo_call(selector: &str) -> Option<PseudoCall> {
    let bytes = selector.as_bytes();
    let mut i = 0usize;
    let mut brackets = 0i32;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 1;
                if i < bytes.len() {
                    let ch = selector[i..].chars().next()?;
                    i += ch.len_utf8();
                }
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'\\' => {
                i += 1;
                if i < bytes.len() {
                    let ch = selector[i..].chars().next()?;
                    i += ch.len_utf8();
                }
                continue;
            }
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
                continue;
            }
            b'[' => {
                brackets += 1;
                i += 1;
                continue;
            }
            b']' => {
                brackets -= 1;
                i += 1;
                continue;
            }
            b':' if brackets <= 0 => {
                let rest = &selector[i + 1..];
                for name in PSEUDO_NAMES {
                    let name: &'static str = *name;
                    if rest.len() > name.len()
                        && rest.as_bytes()[..name.len()]
                            .eq_ignore_ascii_case(name.as_bytes())
                        && rest.as_bytes()[name.len()] == b'('
                    {
                        let open = i + 1 + name.len();
                        let track_quotes = name.starts_with("contains");
                        if let Some(close) = find_paren_close(selector, open, track_quotes) {
                            return Some(PseudoCall {
                                start: i,
                                end: close + 1,
                                name,
                                arg: selector[open + 1..close].to_string(),
                            });
                        }
                    }
                }
                i += 1;
                continue;
            }
            _ => {}
        }
        let ch = selector[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }
    None
}

/// Tags every element satisfying a Rust-side predicate with a temporary
/// attribute, replaces the unsupported selector fragment with that attribute,
/// and lets the normal selector pipeline evaluate the rest.
fn apply_tag_filter(
    doc: &Document,
    root: NodeRef,
    selector: &str,
    start: usize,
    end: usize,
    ids: &[NodeId],
) -> Vec<NodeId> {
    let before = &selector[..start];
    let after = &selector[end..];
    let mut tag = 0u32;
    let attr = loop {
        let candidate = format!("data-dexvm-post-{tag}");
        if !selector.contains(&candidate) {
            break candidate;
        }
        tag += 1;
    };
    for id in ids {
        NodeRef::new(*id, &doc.tree).set_attr(&attr, "");
    }
    let replacement = format!("{before}[{attr}]{after}");
    let out = select_matches(doc, root, &replacement);
    for id in ids {
        NodeRef::new(*id, &doc.tree).remove_attr(&attr);
    }
    out
}

fn element_sibling_index(node: NodeRef) -> usize {
    let mut idx = 0usize;
    let mut cur = node.prev_element_sibling();
    while let Some(prev) = cur {
        idx += 1;
        cur = prev.prev_element_sibling();
    }
    idx
}

fn element_candidates<'a>(root: NodeRef<'a>) -> impl Iterator<Item = NodeRef<'a>> {
    std::iter::once(root)
        .chain(root.descendants())
        .filter(|node| node.is_element())
}

fn select_pseudo(doc: &Document, root: NodeRef, selector: &str, call: PseudoCall) -> Vec<NodeId> {
    let ids: Vec<NodeId> = match call.name {
        "contains" | "containsdata" | "containsown" => {
            let kind = if call.name == "containsown" {
                ContainsKind::Own
            } else {
                ContainsKind::All
            };
            let needle = normalize_text(
                call.arg
                    .trim()
                    .trim_matches(|c| c == '"' || c == '\''),
            );
            element_candidates(root)
                .filter(|node| node_text_contains(node, kind, &needle))
                .map(|node| node.id)
                .collect()
        }
        "matches" | "matchesown" => {
            let Ok(re) = fancy_regex::Regex::new(call.arg.trim()) else {
                return Vec::new();
            };
            let own = call.name == "matchesown";
            element_candidates(root)
                .filter(|node| {
                    let text = if own {
                        soup_own_text(*node)
                    } else {
                        soup_text(*node)
                    };
                    re.is_match(&text).unwrap_or(false)
                })
                .map(|node| node.id)
                .collect()
        }
        "eq" | "lt" | "gt" => {
            let Ok(index) = call.arg.trim().parse::<i32>() else {
                return Vec::new();
            };
            element_candidates(root)
                .filter(|node| {
                    let sib = element_sibling_index(*node) as i32;
                    match call.name {
                        "eq" => sib == index,
                        "lt" => sib < index,
                        _ => sib > index,
                    }
                })
                .map(|node| node.id)
                .collect()
        }
        _ => Vec::new(),
    };
    apply_tag_filter(doc, root, selector, call.start, call.end, &ids)
}

/// Splits a selector list on commas that are not inside `[...]`, `(...)` or quotes.
fn split_top_level_commas(selector: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut start = 0;
    for (i, c) in selector.char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '[' | '(') => depth += 1,
            (None, ']' | ')') => depth -= 1,
            (None, ',') if depth == 0 => {
                parts.push(&selector[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&selector[start..]);
    parts
}

enum AttrSpecialKind {
    NotEqual { attr: String, value: String },
    NameStartsWith { prefix: String },
}

struct AttrSpecial {
    start: usize,
    end: usize,
    kind: AttrSpecialKind,
}

fn find_bracket_close(s: &str, open: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = open + 1;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 1;
                if i < bytes.len() {
                    i += s[i..].chars().next()?.len_utf8();
                }
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'\\' => {
                i += 1;
                if i < bytes.len() {
                    i += s[i..].chars().next()?.len_utf8();
                }
            }
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
            }
            b']' => return Some(i),
            _ => i += s[i..].chars().next()?.len_utf8(),
        }
    }
    None
}

fn find_unquoted(s: &str, needle: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 1;
                if i < bytes.len() {
                    i += s[i..].chars().next()?.len_utf8();
                }
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = Some(b);
            i += 1;
            continue;
        }
        if s[i..].starts_with(needle) {
            return Some(i);
        }
        let ch = s[i..].chars().next()?;
        i += ch.len_utf8();
    }
    None
}

fn find_first_attr_selector_special(selector: &str) -> Option<AttrSpecial> {
    let bytes = selector.as_bytes();
    let mut i = 0usize;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 1;
                if i < bytes.len() {
                    i += selector[i..].chars().next()?.len_utf8();
                }
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'\\' => {
                i += 1;
                if i < bytes.len() {
                    i += selector[i..].chars().next()?.len_utf8();
                }
            }
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
            }
            b'[' => {
                let close = find_bracket_close(selector, i)?;
                let content = selector[i + 1..close].trim();
                if content.starts_with('^') && !content.starts_with("^=") {
                    let prefix = content[1..].trim();
                    if !prefix.is_empty() && !prefix.contains('=') {
                        return Some(AttrSpecial {
                            start: i,
                            end: close + 1,
                            kind: AttrSpecialKind::NameStartsWith {
                                prefix: unquote_attr_val(prefix).to_string(),
                            },
                        });
                    }
                }
                if let Some(op) = find_unquoted(content, "!=") {
                    let attr = content[..op].trim();
                    let raw = content[op + 2..].trim();
                    if !attr.is_empty() && !attr.chars().any(|c| c.is_whitespace()) {
                        return Some(AttrSpecial {
                            start: i,
                            end: close + 1,
                            kind: AttrSpecialKind::NotEqual {
                                attr: attr.to_string(),
                                value: unquote_attr_val(raw).to_string(),
                            },
                        });
                    }
                }
                i = close + 1;
            }
            _ => {
                i += selector[i..].chars().next()?.len_utf8();
            }
        }
    }
    None
}

fn selector_needs_custom(selector: &str) -> bool {
    let trimmed = selector.trim_start();
    if trimmed.starts_with('>') || trimmed.starts_with('+') || trimmed.starts_with('~') {
        return true;
    }
    if selector.contains('|') {
        return true;
    }
    let rewritten = rewrite_literal_attr_regex(selector);
    split_attr_regex(&rewritten).is_some()
        || find_first_attr_selector_special(&rewritten).is_some()
        || find_first_pseudo_call(&rewritten).is_some()
}

fn node_matches_selector(doc: &Document, node: NodeRef, selector: &str) -> bool {
    if !node.is_element() {
        return false;
    }
    let parts = split_top_level_commas(selector);
    if parts.len() > 1 {
        return parts
            .iter()
            .any(|part| node_matches_selector(doc, node, part.trim()));
    }
    let trimmed = selector.trim();
    if trimmed.is_empty() {
        return false;
    }
    if !selector_needs_custom(trimmed) {
        if let Some(matcher) = select_selector(trimmed) {
            return matcher.match_element(&node);
        }
        return false;
    }
    if trimmed.starts_with('>') || trimmed.starts_with('+') || trimmed.starts_with('~') {
        return select_matches(doc, node, selector).contains(&node.id);
    }
    select_matches(doc, doc.root(), selector).contains(&node.id)
}

fn select_matches(doc: &Document, root: NodeRef, selector: &str) -> Vec<NodeId> {
    let parts = split_top_level_commas(selector);
    if parts.len() > 1 {
        let mut out = Vec::new();
        for part in parts {
            for id in select_matches(doc, root, part.trim()) {
                if !out.contains(&id) {
                    out.push(id);
                }
            }
        }
        return out;
    }
    let rewritten = rewrite_literal_attr_regex(selector);
    if let Some((left, attr, pat, tail)) = split_attr_regex(&rewritten) {
        let Ok(re) = fancy_regex::Regex::new(&pat) else {
            return Vec::new();
        };
        let mut matched = select_matches(doc, root, &left);
        matched.retain(|id| {
            attr_value_ci(NodeRef::new(*id, &doc.tree), &attr)
                .map(|v| re.is_match(&v).unwrap_or(false))
                .unwrap_or(false)
        });
        if let Some(tail) = tail {
            let mut out = Vec::new();
            for id in matched {
                let sub = NodeRef::new(id, &doc.tree);
                for cid in select_matches(doc, sub, &tail) {
                    if !out.contains(&cid) {
                        out.push(cid);
                    }
                }
            }
            return out;
        }
        return matched;
    }
    let attr_special = find_first_attr_selector_special(&rewritten);
    let mut pseudo_call = find_first_pseudo_call(&rewritten);
    let pseudo_first = match (&attr_special, &pseudo_call) {
        (Some(special), Some(call)) => call.start < special.start,
        (None, Some(_)) => true,
        _ => false,
    };
    if pseudo_first {
        if let Some(call) = pseudo_call.take() {
            return select_pseudo(doc, root, &rewritten, call);
        }
    }
    if let Some(special) = attr_special {
        let ids: Vec<NodeId> = element_candidates(root)
            .filter(|node| match &special.kind {
                AttrSpecialKind::NotEqual { attr, value } => {
                    let actual = attr_value_ci(*node, attr).unwrap_or_default();
                    !actual.to_lowercase().eq(&value.to_lowercase())
                }
                AttrSpecialKind::NameStartsWith { prefix } => {
                    let want = prefix.to_lowercase();
                    node.attrs().iter().any(|a| {
                        let key: &str = a.name.local.as_ref();
                        key.to_lowercase().starts_with(&want)
                    })
                }
            })
            .map(|node| node.id)
            .collect();
        return apply_tag_filter(doc, root, &rewritten, special.start, special.end, &ids);
    }
    if let Some(call) = pseudo_call {
        return select_pseudo(doc, root, &rewritten, call);
    }
    select_matches_inner(doc, root, &rewritten)
}

fn select_matches_inner(doc: &Document, root: NodeRef, selector: &str) -> Vec<NodeId> {
    let namespaced = if selector.contains('|') {
        xml::rewrite_namespaces(doc, selector)
    } else {
        selector.to_string()
    };
    if let Some(ids) = select_relative_matches(doc, root, &namespaced) {
        return ids;
    }
    let Some(matcher) = select_selector(&namespaced) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if matcher.match_element(&root) {
        out.push(root.id);
    }
    out.extend(
        Selection::from(root)
            .select_matcher(&matcher)
            .nodes()
            .iter()
            .map(|n| n.id),
    );
    out
}

/// jsoup's block-level tags, which separate the text around them with a space.
const BLOCK_TAGS: &[&str] = &[
    "html", "head", "body", "frameset", "script", "noscript", "style", "meta", "link", "title",
    "frame", "noframes", "section", "nav", "aside", "hgroup", "header", "footer", "p", "h1", "h2",
    "h3", "h4", "h5", "h6", "ul", "ol", "pre", "div", "blockquote", "hr", "address", "figure",
    "figcaption", "form", "fieldset", "ins", "del", "dl", "dt", "dd", "li", "table", "caption",
    "thead", "tfoot", "tbody", "colgroup", "col", "tr", "th", "td", "video", "audio", "canvas",
    "details", "menu", "plaintext", "template", "article", "main", "svg", "math", "center", "dir",
    "applet", "marquee", "listing",
];

/// Block tags jsoup nevertheless formats inline (`Tag.formatAsBlock` is false).
const FORMAT_AS_INLINE_TAGS: &[&str] = &[
    "title", "p", "h1", "h2", "h3", "h4", "h5", "h6", "pre", "address", "li", "th", "td", "script",
    "style", "ins", "del",
];

fn append_space(out: &mut String) {
    if !out.is_empty() && !out.ends_with(' ') {
        out.push(' ');
    }
}

/// Appends a text node, collapsing whitespace unless it is inside a `<pre>`.
fn append_text(node: &NodeRef, out: &mut String) {
    let text = node.text();
    let mut ancestor = node.parent();
    while let Some(element) = ancestor {
        if element.has_name("pre") || element.has_name("textarea") {
            out.push_str(&text);
            return;
        }
        ancestor = element.parent();
    }
    for c in text.chars() {
        match c {
            ' ' | '\t' | '\n' | '\r' | '\u{c}' | '\u{a0}' => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            '\u{200b}' | '\u{ad}' => {}
            _ => out.push(c),
        }
    }
}

/// jsoup Element.text(): normalized descendant text, without script and style
/// content. Only block elements and `<br>` separate words.
fn soup_text(node: NodeRef) -> String {
    fn collect(node: NodeRef, out: &mut String) {
        if node.is_text() {
            append_text(&node, out);
            return;
        }
        let name = node
            .node_name()
            .map(|name| name.to_ascii_lowercase())
            .unwrap_or_default();
        let is_block = BLOCK_TAGS.contains(&name.as_str());
        if is_block || name == "br" {
            append_space(out);
        }
        if name != "script" && name != "style" {
            for child in node.children() {
                collect(child, out);
            }
        }
        let before_inline = node.next_sibling().is_some_and(|next| {
            next.is_text()
                || next.node_name().is_some_and(|name| {
                    let name = name.to_ascii_lowercase();
                    !BLOCK_TAGS.contains(&name.as_str())
                        || FORMAT_AS_INLINE_TAGS.contains(&name.as_str())
                })
        });
        if is_block && before_inline {
            append_space(out);
        }
    }
    let mut out = String::new();
    collect(node, &mut out);
    out.trim().to_string()
}

/// jsoup Element.ownText(): normalized text of the direct text nodes.
fn soup_own_text(node: NodeRef) -> String {
    let mut out = String::new();
    for child in node.children() {
        if child.is_text() {
            append_text(&child, &mut out);
        } else if child.has_name("br") {
            append_space(&mut out);
        }
    }
    out.trim().to_string()
}

fn jsoup_elements(vm: &mut Vm, doc: JsoupDocRef, ids: Vec<NodeId>) -> R {
    alloc(
        vm,
        "Lorg/jsoup/select/Elements;",
        Native::JsoupElements { doc, ids },
    )
}

pub(crate) fn jsoup_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Response { body, request, .. }) = payload(vm, args[0]) else {
        return Err(uoe(vm, "asJsoup: response body missing"));
    };
    let text = decode_html(body.as_deref().unwrap_or(b""), None);
    let doc = Document::from(text);
    let base = match payload(vm, *request) {
        Some(Native::Request { url, .. }) => Some(url.clone()),
        _ => None,
    };
    let mut refd = JsoupDocRef::new(doc);
    refd.base = base;
    alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(refd))
}

/// `Jsoup.parse(html, baseUri)`.
pub(crate) fn jsoup_parse_string(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[0])?;
    let base = jstr(vm, args[1])?;
    let mut doc = JsoupDocRef::new(Document::from(text));
    doc.base = Some(base);
    alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(doc))
}

fn jsoup_parse_string_default(vm: &mut Vm, args: &[JValue]) -> R {
    let base = new_str(vm, "");
    jsoup_parse_string(vm, &[args[0], base])
}

fn jsoup_parse_body_fragment(vm: &mut Vm, args: &[JValue]) -> R {
    let base = if args.len() > 1 {
        args[1]
    } else {
        new_str(vm, "")
    };
    jsoup_parse_string(vm, &[args[0], base])
}

fn jsoup_first_selector_arg(vm: &mut Vm, args: &[JValue]) -> Result<String, NatErr> {
    jstr(vm, args[1]).map_err(|_| npe(vm))
}

fn doc_of(vm: &mut Vm, v: JValue) -> Result<JsoupDocRef, NatErr> {
    let Some(n) = payload(vm, v) else {
        return Err(npe(vm));
    };
    let Some(doc) = doc_of_payload(n) else {
        return Err(npe(vm));
    };
    Ok(doc)
}

pub(crate) fn doc_of_payload(n: &Native) -> Option<JsoupDocRef> {
    match n {
        Native::JsoupDoc(doc) => Some(doc.clone()),
        Native::JsoupElement { doc, .. } | Native::JsoupElements { doc, .. } => Some(doc.clone()),
        _ => None,
    }
}

pub(crate) fn element_id_of(n: &Native) -> Option<NodeId> {
    match n {
        Native::JsoupElement { id, .. } => Some(*id),
        Native::JsoupDoc(doc) => Some(doc.doc.root().id),
        _ => None,
    }
}

pub(crate) fn document_select(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = jsoup_first_selector_arg(vm, args)?;
    document_select_impl(vm, args, selector)
}

fn document_select_impl(vm: &mut Vm, args: &[JValue], selector: String) -> R {
    let doc = doc_of(vm, args[0])?;
    let ids = {
        let d = &*doc.doc;
        let root = d.root();
        select_matches(d, root, &selector)
    };
    jsoup_elements(vm, doc, ids)
}

pub(crate) fn document_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc,) = (doc_of(vm, args[0])?,);
    let root = doc.doc.root();
    let text = soup_text(root);
    Ok(vm.alloc_string(&text))
}

pub(crate) fn document_location(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    Ok(vm.alloc_string(doc.base.as_deref().unwrap_or("")))
}

pub(crate) fn document_title(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let title = {
        let root = doc.doc.root();
        select_matches(&doc.doc, root, "title")
            .first()
            .map(|id| soup_text(node_ref_of(&doc.doc, *id)))
            .unwrap_or_default()
    };
    Ok(vm.alloc_string(&title))
}

pub(crate) fn element_select(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = jsoup_first_selector_arg(vm, args)?;
    element_select_impl(vm, args, selector)
}

fn element_select_impl(vm: &mut Vm, args: &[JValue], selector: String) -> R {
    let doc = doc_of(vm, args[0])?;
    let node_id = payload(vm, args[0])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    let ids = {
        let d = &*doc.doc;
        let node = NodeRef::new(node_id, &d.tree);
        select_matches(d, node, &selector)
    };
    jsoup_elements(vm, doc, ids)
}

pub(crate) fn element_select_first(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let node = payload(vm, args[0])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    let selector = jsoup_first_selector_arg(vm, args)?;
    select_first_at(vm, doc, node, &selector)
}

fn select_first_at(vm: &mut Vm, doc: JsoupDocRef, node: NodeId, selector: &str) -> R {
    let out_id = {
        let d = &*doc.doc;
        let node_ref = NodeRef::new(node, &d.tree);
        if selector_needs_custom(selector) {
            let ids = select_matches(d, node_ref, selector);
            return match ids.first() {
                Some(id) => alloc(
                    vm,
                    "Lorg/jsoup/nodes/Element;",
                    Native::JsoupElement { doc, id: *id },
                ),
                None => Ok(JValue::Null),
            };
        }
        let Some(matcher) = select_selector(selector) else {
            return Ok(JValue::Null);
        };
        if matcher.match_element(&node_ref) {
            Some(node)
        } else {
            Selection::from(node_ref)
                .select_single_matcher(&matcher)
                .nodes()
                .first()
                .map(|n| n.id)
        }
    };
    match out_id {
        Some(id) => alloc(
            vm,
            "Lorg/jsoup/nodes/Element;",
            Native::JsoupElement { doc, id },
        ),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn element_text(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.doc;
    let node = node_ref_of(d, id);
    Ok(vm.alloc_string(&soup_text(node)))
}

pub(crate) fn element_data(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let id = payload(vm, args[0])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    let node = node_ref_of(&doc.doc, id);
    let name = node.node_name().unwrap_or_default().to_ascii_lowercase();
    let data = if matches!(name.as_str(), "script" | "style" | "textarea" | "title") {
        node.text().to_string()
    } else {
        String::new()
    };
    Ok(vm.alloc_string(&data))
}

pub(crate) fn element_val(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let id = payload(vm, args[0])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    let node = node_ref_of(&doc.doc, id);
    let value = if node
        .node_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("textarea"))
    {
        node.text().to_string()
    } else {
        attr_value_ci(node, "value").unwrap_or_default()
    };
    Ok(vm.alloc_string(&value))
}

pub(crate) fn element_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, name) = (doc_of(vm, args[0])?, jsoup_first_selector_arg(vm, args)?);
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.doc;
    let node = node_ref_of(d, id);
    let v = element_attr_resolved(&doc, node, &name);
    Ok(vm.alloc_string(&v))
}

/// jsoup `abs:` attribute semantics: resolve a relative URL against the
/// document base URI (the response URL). Leading/trailing whitespace is
/// trimmed first: some WordPress themes emit attributes like
/// `src=" https://host/img.jpg"`, which real jsoup keeps verbatim and
/// java.net.URL then mangles into a relative join.
fn element_set_id(vm: &mut Vm, args: &[JValue]) -> R {
    let key = new_str(vm, "id");
    element_set_attr(vm, &[args[0], key, args[1]])
}

fn jsoup_abs_attr(doc: &JsoupDocRef, raw: &str) -> String {
    let raw = raw.trim();
    let Some(base) = doc.base.as_ref() else {
        return raw.to_string();
    };
    if raw.is_empty() {
        return String::new();
    }
    resolve_url(base, raw)
}

pub(crate) fn element_children(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.doc;
    let node = node_ref_of(d, id);
    // wasm: Jsoup Element.children() returns only child Elements, excluding text/comment nodes.
    let ids: Vec<dom_query::NodeId> = node.element_children().iter().map(|c| c.id).collect();
    jsoup_elements(vm, doc, ids)
}

pub(crate) fn element_parent(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.doc;
    let node = node_ref_of(d, id);
    match node.parent() {
        Some(p) => alloc(
            vm,
            "Lorg/jsoup/nodes/Element;",
            Native::JsoupElement {
                doc: doc.clone(),
                id: p.id,
            },
        ),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn element_parents(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let id = payload(vm, args[0])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    let ids = node_ref_of(&doc.doc, id)
        .ancestors(None)
        .into_iter()
        .filter(|node| node.is_element())
        .map(|node| node.id)
        .collect();
    jsoup_elements(vm, doc, ids)
}

pub(crate) fn element_previous_sibling(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let id = payload(vm, args[0])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    let previous = node_ref_of(&doc.doc, id)
        .prev_element_sibling()
        .map(|node| node.id);
    match previous {
        Some(id) => alloc(
            vm,
            "Lorg/jsoup/nodes/Element;",
            Native::JsoupElement { doc, id },
        ),
        None => Ok(JValue::Null),
    }
}

fn element_next_sibling(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let id = payload(vm, args[0])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    let next = node_ref_of(&doc.doc, id)
        .next_element_sibling()
        .map(|node| node.id);
    match next {
        Some(id) => alloc(
            vm,
            "Lorg/jsoup/nodes/Element;",
            Native::JsoupElement { doc, id },
        ),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn element_abs_url(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, name) = (doc_of(vm, args[0])?, jsoup_first_selector_arg(vm, args)?);
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.doc;
    let node = node_ref_of(d, id);
    let v = attr_value_ci(node, &name).unwrap_or_default();
    Ok(vm.alloc_string(&jsoup_abs_attr(&doc, &v)))
}

pub(crate) fn element_has_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, name) = (doc_of(vm, args[0])?, jsoup_first_selector_arg(vm, args)?);
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.doc;
    let node = node_ref_of(d, id);
    let has = node_has_attr_jsoup(&doc, node, &name);
    Ok(JValue::Int(i32::from(has)))
}

pub(crate) fn element_id_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.doc;
    let node = node_ref_of(d, id);
    let value = attr_value_ci(node, "id").unwrap_or_default();
    Ok(vm.alloc_string(&value))
}

fn element_class_name(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let class = attr_value_ci(node_ref_of(&doc.doc, id), "class").unwrap_or_default();
    Ok(new_str(vm, class.trim()))
}

pub(crate) fn element_tag_name(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.doc;
    let node = node_ref_of(d, id);
    let tag = element_display_name(node);
    Ok(vm.alloc_string(&tag))
}

/// wasm: `Element.isBlock()` — block-level tag check used by some parsers.
pub(crate) fn element_is_block(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.doc;
    let node = node_ref_of(d, id);
    let tag = node.node_name().unwrap_or_default().to_lowercase();
    let block = BLOCK_TAGS.contains(&tag.as_str());
    Ok(JValue::Int(i32::from(block)))
}

pub(crate) fn element_own_text(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.doc;
    let node = node_ref_of(d, id);
    Ok(vm.alloc_string(&soup_own_text(node)))
}

pub(crate) fn element_html(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.doc;
    let node = node_ref_of(d, id);
    Ok(vm.alloc_string(node.inner_html().as_ref()))
}

pub(crate) fn element_outer_html(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.doc;
    let node = node_ref_of(d, id);
    Ok(vm.alloc_string(node.html().as_ref()))
}

pub(crate) fn elements_first(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    match ids.first() {
        Some(id) => alloc(
            vm,
            "Lorg/jsoup/nodes/Element;",
            Native::JsoupElement { doc, id: *id },
        ),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn elements_get(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    let idx = int_of(vm, args[1]);
    match ids.get(idx as usize) {
        Some(id) => alloc(
            vm,
            "Lorg/jsoup/nodes/Element;",
            Native::JsoupElement { doc, id: *id },
        ),
        None => Err(aioobe(vm, idx, ids.len() as i32)),
    }
}

pub(crate) fn elements_size(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::JsoupElements { ids, .. }) => Ok(JValue::Int(ids.len() as i32)),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn elements_is_empty(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::JsoupElements { ids, .. }) => Ok(JValue::Int(i32::from(ids.is_empty()))),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn elements_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    let d = &*doc.doc;
    let mut parts = Vec::new();
    for id in &ids {
        parts.push(soup_text(node_ref_of(d, *id)));
    }
    Ok(vm.alloc_string(&parts.join(" ")))
}

pub(crate) fn elements_last(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    match ids.last() {
        Some(id) => alloc(
            vm,
            "Lorg/jsoup/nodes/Element;",
            Native::JsoupElement { doc, id: *id },
        ),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn elements_each_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    let d = &*doc.doc;
    let mut items = Vec::new();
    for id in &ids {
        let text = soup_text(node_ref_of(d, *id));
        if !text.trim().is_empty() {
            items.push(vm.alloc_string(&text));
        }
    }
    list_alloc(vm, items)
}

pub(crate) fn elements_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    let name = jsoup_first_selector_arg(vm, args)?;
    let d = &*doc.doc;
    let mut value = String::new();
    for id in &ids {
        let node = node_ref_of(d, *id);
        if node_has_attr_jsoup(&doc, node, &name) {
            value = element_attr_resolved(&doc, node, &name);
            break;
        }
    }
    Ok(vm.alloc_string(&value))
}

pub(crate) fn elements_each_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    let name = jsoup_first_selector_arg(vm, args)?;
    let d = &*doc.doc;
    let mut items = Vec::new();
    for id in &ids {
        let node = node_ref_of(d, *id);
        if !node_has_attr_jsoup(&doc, node, &name) {
            continue;
        }
        let v = element_attr_resolved(&doc, node, &name);
        items.push(vm.alloc_string(&v));
    }
    list_alloc(vm, items)
}

pub(crate) fn elements_select(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    let selector = jsoup_first_selector_arg(vm, args)?;
    let d = &*doc.doc;
    let mut out = Vec::new();
    for id in &ids {
        for found in select_matches(d, node_ref_of(d, *id), &selector) {
            if !out.contains(&found) {
                out.push(found);
            }
        }
    }
    jsoup_elements(vm, doc, out)
}

// ---------------------------------------------------------------------------
// audit-gap natives: parser/entities, evaluators, text nodes, attributes,
// element & elements mutations
// ---------------------------------------------------------------------------

fn elements_payload(vm: &mut Vm, v: JValue) -> Result<(JsoupDocRef, Vec<NodeId>), NatErr> {
    match payload(vm, v) {
        Some(Native::JsoupElements { doc, ids }) => Ok((doc.clone(), ids.clone())),
        _ => Err(npe(vm)),
    }
}

fn element_payload(vm: &mut Vm, v: JValue) -> Result<(JsoupDocRef, NodeId), NatErr> {
    let doc = doc_of(vm, v)?;
    let id = payload(vm, v)
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    Ok((doc, id))
}

fn obj_class_desc(vm: &Vm, v: JValue) -> Option<String> {
    let id = match v {
        JValue::Obj(id) => id,
        _ => return None,
    };
    let o = vm.arena.get(id)?;
    let cl = vm.classes.get(o.class as usize)?;
    Some(vm.str_of(cl.descriptor).to_string())
}

fn eval_selector_of(vm: &mut Vm, v: JValue) -> Result<String, NatErr> {
    let Some(Native::Str(s)) = payload(vm, v) else {
        return Err(iae(vm, "not an Evaluator"));
    };
    let desc = obj_class_desc(vm, v);
    if desc.as_deref().is_some_and(|d| d.ends_with("$Class;")) {
        Ok(s.split_whitespace()
            .map(|c| format!(".{c}"))
            .collect::<Vec<_>>()
            .join(""))
    } else if desc.as_deref().is_some_and(|d| d.ends_with("$Id;")) {
        Ok(format!("#{s}"))
    } else {
        Ok(s.clone())
    }
}

fn textnode_alloc(vm: &mut Vm, text: &str) -> R {
    alloc(
        vm,
        "Lorg/jsoup/nodes/TextNode;",
        Native::Str(text.to_string()),
    )
}

fn attribute_alloc(vm: &mut Vm, key: &str, value: &str) -> R {
    let k = new_str(vm, key);
    let v = new_str(vm, value);
    alloc(vm, "Lorg/jsoup/nodes/Attribute;", Native::Pair(k, v))
}

fn fragment_first_element(doc: &Document) -> Option<NodeId> {
    doc.html_root().element_children().first().map(|n| n.id)
}

fn whole_text_of(node: NodeRef) -> String {
    fn collect(node: NodeRef, out: &mut String) {
        if node.is_text() {
            out.push_str(node.text().as_ref());
            return;
        }
        if node.node_name().is_some_and(|n| n.eq_ignore_ascii_case("br")) {
            out.push('\n');
            return;
        }
        for child in node.children() {
            collect(child, out);
        }
    }
    let mut s = String::new();
    collect(node, &mut s);
    s
}

fn elements_matching(
    vm: &mut Vm,
    doc: JsoupDocRef,
    root_id: NodeId,
    include_self: bool,
    mut pred: impl FnMut(&NodeRef<'_>) -> bool,
) -> R {
    let d = &*doc.doc;
    let root = node_ref_of(d, root_id);
    let mut ids = Vec::new();
    if include_self && root.is_element() && pred(&root) {
        ids.push(root.id);
    }
    for node in root.descendants() {
        if node.is_element() && pred(&node) {
            ids.push(node.id);
        }
    }
    jsoup_elements(vm, doc, ids)
}

fn unescape_entities(s: &str, strict: bool) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'&' {
            let c = s[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
            continue;
        }
        let start = i + 1;
        let mut j = start;
        if j < b.len() && b[j] == b'#' {
            j += 1;
            while j < b.len() && b[j].is_ascii_hexdigit() {
                j += 1;
            }
        } else {
            while j < b.len() && b[j].is_ascii_alphanumeric() {
                j += 1;
            }
        }
        let terminated = j < b.len() && b[j] == b';';
        let name = &s[start..j];
        let lenient = !strict && j > start;
        let decoded = if terminated || lenient {
            named_entity(name)
        } else {
            None
        };
        match decoded {
            Some(repl) => {
                out.push_str(&repl);
                i = j + usize::from(terminated);
            }
            None => {
                out.push('&');
                i += 1;
            }
        }
    }
    out
}

fn named_entity(name: &str) -> Option<String> {
    if let Some(digits) = name.strip_prefix('#') {
        let code = if let Some(hex) = digits
            .strip_prefix('x')
            .or_else(|| digits.strip_prefix('X'))
        {
            u32::from_str_radix(hex, 16)
        } else {
            digits.parse::<u32>()
        };
        return code.ok().and_then(char::from_u32).map(|c| c.to_string());
    }
    let s = match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{a0}",
        "copy" => "\u{a9}",
        "reg" => "\u{ae}",
        "trade" => "\u{2122}",
        "hellip" => "\u{2026}",
        "mdash" => "\u{2014}",
        "ndash" => "\u{2013}",
        "lsquo" => "\u{2018}",
        "rsquo" => "\u{2019}",
        "ldquo" => "\u{201c}",
        "rdquo" => "\u{201d}",
        "sbquo" => "\u{201a}",
        "bdquo" => "\u{201e}",
        "laquo" => "\u{ab}",
        "raquo" => "\u{bb}",
        "bull" => "\u{2022}",
        "middot" => "\u{b7}",
        "dagger" => "\u{2020}",
        "Dagger" => "\u{2021}",
        "permil" => "\u{2030}",
        "prime" => "\u{2032}",
        "Prime" => "\u{2033}",
        "larr" => "\u{2190}",
        "uarr" => "\u{2191}",
        "rarr" => "\u{2192}",
        "darr" => "\u{2193}",
        "harr" => "\u{2194}",
        "prop" => "\u{221d}",
        "infin" => "\u{221e}",
        "sum" => "\u{2211}",
        "prod" => "\u{220f}",
        "radic" => "\u{221a}",
        "le" => "\u{2264}",
        "ge" => "\u{2265}",
        "ne" => "\u{2260}",
        "asymp" => "\u{2248}",
        "equiv" => "\u{2261}",
        "sub" => "\u{2282}",
        "sup" => "\u{2283}",
        "nsub" => "\u{2284}",
        "sube" => "\u{2286}",
        "supe" => "\u{2287}",
        "oplus" => "\u{2295}",
        "otimes" => "\u{2297}",
        "cap" => "\u{2229}",
        "cup" => "\u{222a}",
        "in" => "\u{2208}",
        "notin" => "\u{2209}",
        "empty" => "\u{2205}",
        "exists" => "\u{2203}",
        "forall" => "\u{2200}",
        "and" => "\u{2227}",
        "or" => "\u{2228}",
        "not" => "\u{ac}",
        "plusmn" => "\u{b1}",
        "times" => "\u{d7}",
        "divide" => "\u{f7}",
        "deg" => "\u{b0}",
        "para" => "\u{b6}",
        "sect" => "\u{a7}",
        "micro" => "\u{b5}",
        "cent" => "\u{a2}",
        "pound" => "\u{a3}",
        "euro" => "\u{20ac}",
        "yen" => "\u{a5}",
        "curren" => "\u{a4}",
        "brvbar" => "\u{a6}",
        "frac12" => "\u{bd}",
        "frac14" => "\u{bc}",
        "frac34" => "\u{be}",
        "sup2" => "\u{b2}",
        "sup3" => "\u{b3}",
        "sup1" => "\u{b9}",
        "shy" => "\u{ad}",
        "auml" => "\u{e4}",
        "ouml" => "\u{f6}",
        "uuml" => "\u{fc}",
        "aacute" => "\u{e1}",
        "eacute" => "\u{e9}",
        "iacute" => "\u{ed}",
        "oacute" => "\u{f3}",
        "uacute" => "\u{fa}",
        "acirc" => "\u{e2}",
        "ecirc" => "\u{ea}",
        "icirc" => "\u{ee}",
        "ocirc" => "\u{f4}",
        "ucirc" => "\u{fb}",
        "atilde" => "\u{e3}",
        "otilde" => "\u{f5}",
        "ntilde" => "\u{f1}",
        "ccedil" => "\u{e7}",
        "szlig" => "\u{df}",
        "agrave" => "\u{e0}",
        "egrave" => "\u{e8}",
        "igrave" => "\u{ec}",
        "ograve" => "\u{f2}",
        "ugrave" => "\u{f9}",
        "AElig" => "\u{c6}",
        "Aacute" => "\u{c1}",
        "Eacute" => "\u{c9}",
        "Iacute" => "\u{cd}",
        "Oacute" => "\u{d3}",
        "Uacute" => "\u{da}",
        "Acirc" => "\u{c2}",
        "Ecirc" => "\u{ca}",
        "Icirc" => "\u{ce}",
        "Ocirc" => "\u{d4}",
        "Ucirc" => "\u{db}",
        "Atilde" => "\u{c3}",
        "Otilde" => "\u{d5}",
        "Ntilde" => "\u{d1}",
        "Ccedil" => "\u{c7}",
        "Aring" => "\u{c5}",
        "aring" => "\u{e5}",
        "Oslash" => "\u{d8}",
        "oslash" => "\u{f8}",
        "ETH" => "\u{d0}",
        "eth" => "\u{f0}",
        "THORN" => "\u{de}",
        "thorn" => "\u{fe}",
        "yuml" => "\u{ff}",
        "iexcl" => "\u{a1}",
        "iquest" => "\u{bf}",
        "uml" => "\u{a8}",
        "acute" => "\u{b4}",
        "cedil" => "\u{b8}",
        "macr" => "\u{af}",
        "tilde" => "\u{2dc}",
        "circ" => "\u{2c6}",
        "zwnj" => "\u{200c}",
        "zwj" => "\u{200d}",
        "lrm" => "\u{200e}",
        "rlm" => "\u{200f}",
        "alpha" => "\u{3b1}",
        "beta" => "\u{3b2}",
        "gamma" => "\u{3b3}",
        "delta" => "\u{3b4}",
        "epsilon" => "\u{3b5}",
        "zeta" => "\u{3b6}",
        "eta" => "\u{3b7}",
        "theta" => "\u{3b8}",
        "iota" => "\u{3b9}",
        "kappa" => "\u{3ba}",
        "lambda" => "\u{3bb}",
        "mu" => "\u{3bc}",
        "nu" => "\u{3bd}",
        "xi" => "\u{3be}",
        "omicron" => "\u{3bf}",
        "pi" => "\u{3c0}",
        "rho" => "\u{3c1}",
        "sigma" => "\u{3c3}",
        "tau" => "\u{3c4}",
        "upsilon" => "\u{3c5}",
        "phi" => "\u{3c6}",
        "chi" => "\u{3c7}",
        "psi" => "\u{3c8}",
        "omega" => "\u{3c9}",
        "Alpha" => "\u{391}",
        "Beta" => "\u{392}",
        "Gamma" => "\u{393}",
        "Delta" => "\u{394}",
        "Epsilon" => "\u{395}",
        "Zeta" => "\u{396}",
        "Eta" => "\u{397}",
        "Theta" => "\u{398}",
        "Iota" => "\u{399}",
        "Kappa" => "\u{39a}",
        "Lambda" => "\u{39b}",
        "Mu" => "\u{39c}",
        "Nu" => "\u{39d}",
        "Xi" => "\u{39e}",
        "Omicron" => "\u{39f}",
        "Pi" => "\u{3a0}",
        "Rho" => "\u{3a1}",
        "Sigma" => "\u{3a3}",
        "Tau" => "\u{3a4}",
        "Upsilon" => "\u{3a5}",
        "Phi" => "\u{3a6}",
        "Chi" => "\u{3a7}",
        "Psi" => "\u{3a8}",
        "Omega" => "\u{3a9}",
        "sigmaf" => "\u{3c2}",
        "thetasym" => "\u{3d1}",
        "upsih" => "\u{3d2}",
        "piv" => "\u{3d6}",
        _ => return None,
    };
    Some(s.to_string())
}

pub(crate) fn parser_unescape_entities(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let strict = bool_of(vm, args[1]);
    Ok(new_str(vm, &unescape_entities(&s, strict)))
}

pub(crate) fn entities_unescape(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    Ok(new_str(vm, &unescape_entities(&s, false)))
}

pub(crate) fn parser_factory(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Lorg/jsoup/parser/Parser;", Native::Opaque)
}

fn xml_parser_factory(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Lorg/jsoup/parser/Parser;", Native::Str("xml".into()))
}

pub(crate) fn safelist_none(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Lorg/jsoup/safety/Safelist;", Native::Opaque)
}

pub(crate) fn validate_not_empty(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    if s.is_empty() {
        return Err(iae(vm, "String must not be empty"));
    }
    Ok(JValue::Null)
}

pub(crate) fn validate_not_null(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0] == JValue::Null {
        return Err(iae(vm, "Object must not be null"));
    }
    Ok(JValue::Null)
}

pub(crate) fn query_parser_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let sel = jstr(vm, args[0])?;
    alloc(vm, "Lorg/jsoup/select/Evaluator;", Native::Str(sel))
}

pub(crate) fn evaluator_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let s = match payload(vm, args[0]) {
        Some(Native::Str(s)) => s.clone(),
        _ => return Err(npe(vm)),
    };
    Ok(new_str(vm, &s))
}

pub(crate) fn evaluator_init(vm: &mut Vm, args: &[JValue]) -> R {
    let this = args[0].as_obj();
    let s = jstr(vm, args[1])?;
    vm.arena.objects[this as usize].native = Some(Native::Str(s));
    Ok(JValue::Null)
}

pub(crate) fn textnode_init(vm: &mut Vm, args: &[JValue]) -> R {
    let this = args[0].as_obj();
    let s = jstr(vm, args[1])?;
    vm.arena.objects[this as usize].native = Some(Native::Str(s));
    Ok(JValue::Null)
}

pub(crate) fn elements_init(vm: &mut Vm, args: &[JValue]) -> R {
    let this = args[0].as_obj();
    vm.arena.objects[this as usize].native = Some(Native::JsoupElements {
        doc: JsoupDocRef::new(Document::from("")),
        ids: Vec::new(),
    });
    Ok(JValue::Null)
}

/// jsoup `TextNode.text()`: whitespace collapsed to single spaces, not trimmed.
pub(crate) fn textnode_text(vm: &mut Vm, args: &[JValue]) -> R {
    let s = match payload(vm, args[0]) {
        Some(Native::Str(s)) => s.clone(),
        _ => return Err(npe(vm)),
    };
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            ' ' | '\t' | '\n' | '\r' | '\u{c}' | '\u{a0}' => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            '\u{200b}' | '\u{ad}' => {}
            _ => out.push(c),
        }
    }
    Ok(new_str(vm, &out))
}

pub(crate) fn textnode_whole_text(vm: &mut Vm, args: &[JValue]) -> R {
    let s = match payload(vm, args[0]) {
        Some(Native::Str(s)) => s.clone(),
        _ => return Err(npe(vm)),
    };
    Ok(new_str(vm, &s))
}

pub(crate) fn attribute_get_key(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Pair(k, _)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(*k)
}

pub(crate) fn attribute_get_value(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Pair(_, v)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(*v)
}

pub(crate) fn attributes_as_list(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::List(items)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    list_alloc(vm, items.clone())
}

pub(crate) fn jsoup_node_name(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::JsoupElement { doc, id }) => {
            let n = node_ref_of(&doc.doc, *id);
            let name = if n.is_text() {
                "#text".to_string()
            } else if n.is_comment() {
                "#comment".to_string()
            } else {
                element_display_name(n)
            };
            Ok(new_str(vm, &name))
        }
        Some(Native::JsoupDoc(_)) => Ok(new_str(vm, "#document")),
        Some(Native::Str(_)) => Ok(new_str(vm, "#text")),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn element_whole_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let text = whole_text_of(node_ref_of(&doc.doc, id));
    Ok(new_str(vm, &text))
}

pub(crate) fn document_whole_text(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let text = whole_text_of(doc.doc.root());
    Ok(new_str(vm, &text))
}

pub(crate) fn element_whole_own_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.doc;
    let node = node_ref_of(d, id);
    let mut text = String::new();
    for child in node.children() {
        if child.is_text() {
            text.push_str(child.text().as_ref());
        } else if child
            .node_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("br"))
        {
            text.push('\n');
        }
    }
    Ok(new_str(vm, &text))
}

fn has_class_ci(node: NodeRef, cls: &str) -> bool {
    attr_value_ci(node, "class").is_some_and(|classes| {
        classes
            .split_ascii_whitespace()
            .any(|c| c.eq_ignore_ascii_case(cls))
    })
}

pub(crate) fn element_has_class(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let cls = jstr(vm, args[1])?;
    let has = has_class_ci(node_ref_of(&doc.doc, id), &cls);
    Ok(JValue::Int(i32::from(has)))
}

pub(crate) fn elements_has_class(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let cls = jstr(vm, args[1])?;
    let d = &*doc.doc;
    let has = ids.iter().any(|id| has_class_ci(node_ref_of(d, *id), &cls));
    Ok(JValue::Int(i32::from(has)))
}

pub(crate) fn elements_remove(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let d = &*doc.doc;
    for id in &ids {
        node_ref_of(d, *id).remove_from_parent();
    }
    Ok(args[0])
}

pub(crate) fn element_child(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let idx = int_of(vm, args[1]);
    let kids = node_ref_of(&doc.doc, id).element_children();
    match kids.get(idx as usize) {
        Some(k) => alloc(
            vm,
            "Lorg/jsoup/nodes/Element;",
            Native::JsoupElement {
                doc: doc.clone(),
                id: k.id,
            },
        ),
        None => Err(aioobe(vm, idx, kids.len() as i32)),
    }
}

pub(crate) fn document_body(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let body = {
        let d = &*doc.doc;
        d.body().map(|n| n.id)
    };
    match body {
        Some(id) => alloc(
            vm,
            "Lorg/jsoup/nodes/Element;",
            Native::JsoupElement { doc, id },
        ),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn document_head(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let head = {
        let d = &*doc.doc;
        d.head().map(|n| n.id)
    };
    match head {
        Some(id) => alloc(
            vm,
            "Lorg/jsoup/nodes/Element;",
            Native::JsoupElement { doc, id },
        ),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn element_select_eval(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = eval_selector_of(vm, args[1])?;
    element_select_impl(vm, args, selector)
}

pub(crate) fn document_select_eval(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = eval_selector_of(vm, args[1])?;
    document_select_impl(vm, args, selector)
}

pub(crate) fn select_first_eval(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let node = payload(vm, args[0])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    let selector = eval_selector_of(vm, args[1])?;
    select_first_at(vm, doc, node, &selector)
}

pub(crate) fn collector_find_first(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = eval_selector_of(vm, args[0])?;
    let doc = doc_of(vm, args[1])?;
    let node = payload(vm, args[1])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    select_first_at(vm, doc, node, &selector)
}

pub(crate) fn element_next_sibling_node(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.doc;
    let node = node_ref_of(d, id);
    match node.next_sibling() {
        Some(s) if s.is_element() => alloc(
            vm,
            "Lorg/jsoup/nodes/Element;",
            Native::JsoupElement {
                doc: doc.clone(),
                id: s.id,
            },
        ),
        Some(s) if s.is_text() => textnode_alloc(vm, s.text().as_ref()),
        Some(s) => alloc(
            vm,
            "Lorg/jsoup/nodes/Element;",
            Native::JsoupElement {
                doc: doc.clone(),
                id: s.id,
            },
        ),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn element_closest(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let sel = jstr(vm, args[1])?;
    let d = &*doc.doc;
    let mut cur = Some(node_ref_of(d, id));
    while let Some(n) = cur {
        if n.is_element() && node_matches_selector(d, n, &sel) {
            return alloc(
                vm,
                "Lorg/jsoup/nodes/Element;",
                Native::JsoupElement {
                    doc: doc.clone(),
                    id: n.id,
                },
            );
        }
        cur = n.parent();
    }
    Ok(JValue::Null)
}

pub(crate) fn element_set_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let name = jstr(vm, args[1])?;
    let value = jstr(vm, args[2])?;
    node_ref_of(&doc.doc, id).set_attr(&name, &value);
    Ok(args[0])
}

pub(crate) fn elements_set_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let name = jstr(vm, args[1])?;
    let value = jstr(vm, args[2])?;
    let d = &*doc.doc;
    for id in &ids {
        node_ref_of(d, *id).set_attr(&name, &value);
    }
    Ok(args[0])
}

pub(crate) fn elements_html(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let d = &*doc.doc;
    let html: Vec<String> = ids
        .iter()
        .map(|id| node_ref_of(d, *id).inner_html().to_string())
        .collect();
    Ok(new_str(vm, &html.join("\n")))
}

pub(crate) fn element_text_nodes(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.doc;
    let items = node_ref_of(d, id)
        .children()
        .iter()
        .filter(|c| c.is_text())
        .map(|c| textnode_alloc(vm, c.text().as_ref()))
        .collect::<Result<Vec<_>, _>>()?;
    list_alloc(vm, items)
}

pub(crate) fn element_child_nodes(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.doc;
    let mut items = Vec::new();
    for c in node_ref_of(d, id).children() {
        if c.is_element() {
            items.push(alloc(
                vm,
                "Lorg/jsoup/nodes/Element;",
                Native::JsoupElement {
                    doc: doc.clone(),
                    id: c.id,
                },
            )?);
        } else if c.is_text() {
            items.push(textnode_alloc(vm, c.text().as_ref())?);
        }
    }
    list_alloc(vm, items)
}

pub(crate) fn element_owner_document(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(doc))
}

pub(crate) fn document_create_element(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = jstr(vm, args[1])?;
    let frag = Document::fragment(format!("<{tag}></{tag}>"));
    let id = fragment_first_element(&frag).ok_or_else(|| iae(vm, format!("bad tag {tag}")))?;
    alloc(
        vm,
        "Lorg/jsoup/nodes/Element;",
        Native::JsoupElement {
            doc: JsoupDocRef::new(frag),
            id,
        },
    )
}

pub(crate) fn elements_clone(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    if ids.is_empty() {
        return jsoup_elements(vm, doc, Vec::new());
    }
    if ids.len() == 1 {
        let frag = node_ref_of(&doc.doc, ids[0]).to_fragment();
        let refd = JsoupDocRef::new(frag);
        let Some(cid) = fragment_first_element(&refd.doc) else {
            return jsoup_elements(vm, refd, Vec::new());
        };
        return jsoup_elements(vm, refd, vec![cid]);
    }
    let d = &*doc.doc;
    let mut html = String::new();
    for id in &ids {
        html.push_str(node_ref_of(d, *id).html().as_ref());
    }
    let frag = Document::fragment(html);
    let refd = JsoupDocRef::new(frag);
    let cloned: Vec<NodeId> = refd
        .doc
        .html_root()
        .element_children()
        .iter()
        .map(|n| n.id)
        .collect();
    jsoup_elements(vm, refd, cloned)
}

pub(crate) fn element_attributes(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.doc;
    let mut items = Vec::new();
    for a in node_ref_of(d, id).attrs() {
        let key = attr_display_name(&a);
        items.push(attribute_alloc(vm, &key, a.value.as_ref())?);
    }
    alloc(vm, "Lorg/jsoup/nodes/Attributes;", Native::List(items))
}

pub(crate) fn element_remove(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    node_ref_of(&doc.doc, id).remove_from_parent();
    Ok(JValue::Null)
}

pub(crate) fn element_class_names(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let classes = attr_value_ci(node_ref_of(&doc.doc, id), "class")
        .map(|c| {
            c.split_whitespace()
                .map(|s| new_str(vm, s))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    set_alloc(vm, classes)
}

pub(crate) fn elements_has_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let d = &*doc.doc;
    let has = ids
        .iter()
        .any(|id| !soup_text(node_ref_of(d, *id)).trim().is_empty());
    Ok(JValue::Int(i32::from(has)))
}

pub(crate) fn elements_prepend(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    let d = &*doc.doc;
    for id in &ids {
        node_ref_of(d, *id).prepend_html(html.as_str());
    }
    Ok(args[0])
}

pub(crate) fn jsoup_parse_parser(vm: &mut Vm, args: &[JValue]) -> R {
    if !matches!(payload(vm, args[2]), Some(Native::Str(_))) {
        return jsoup_parse_string(vm, &[args[0], args[1]]);
    }
    let text = jstr(vm, args[0])?;
    let base = jstr(vm, args[1])?;
    let mut doc = JsoupDocRef::new(xml::parse_xml(&text));
    doc.base = Some(base);
    alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(doc))
}

pub(crate) fn jsoup_clean(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let doc = Document::from(s.as_str());
    let root = doc.root();
    // Match the security-critical part of Jsoup's Cleaner: unsafe executable
    // and embedded-content nodes are discarded, while ordinary markup stays.
    for selector in [
        "script", "style", "iframe", "object", "embed", "applet", "form",
    ] {
        if let Some(matcher) = select_selector(selector) {
            let ids: Vec<_> = Selection::from(root)
                .select_matcher(&matcher)
                .nodes()
                .iter()
                .map(|n| n.id)
                .collect();
            for id in ids {
                NodeRef::new(id, &doc.tree).remove_from_parent();
            }
        }
    }
    Ok(new_str(
        vm,
        doc.body()
            .map(|b| b.inner_html().to_string())
            .unwrap_or_default()
            .as_str(),
    ))
}

pub(crate) fn document_base_uri(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    Ok(new_str(vm, doc.base.as_deref().unwrap_or("")))
}

pub(crate) fn document_get_element_by_id(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let want = jstr(vm, args[1])?;
    let d = &*doc.doc;
    let root = d.root();
    let candidates = std::iter::once(root).chain(root.descendants());
    for node in candidates {
        if node.id_attr().as_deref() == Some(want.as_str()) {
            return alloc(
                vm,
                "Lorg/jsoup/nodes/Element;",
                Native::JsoupElement {
                    doc: doc.clone(),
                    id: node.id,
                },
            );
        }
    }
    Ok(JValue::Null)
}

pub(crate) fn elements_has_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let name = jstr(vm, args[1])?;
    let d = &*doc.doc;
    let has = ids
        .iter()
        .any(|id| node_has_attr_jsoup(&doc, node_ref_of(d, *id), &name));
    Ok(JValue::Int(i32::from(has)))
}

pub(crate) fn document_get_elements_by_class(vm: &mut Vm, args: &[JValue]) -> R {
    elements_by_class(vm, args, false)
}

pub(crate) fn element_get_elements_by_class(vm: &mut Vm, args: &[JValue]) -> R {
    elements_by_class(vm, args, true)
}

fn elements_by_class(vm: &mut Vm, args: &[JValue], include_self: bool) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let cls = jstr(vm, args[1])?;
    elements_matching(vm, doc, id, include_self, |n| has_class_ci(*n, &cls))
}

pub(crate) fn document_get_elements_by_tag(vm: &mut Vm, args: &[JValue]) -> R {
    elements_by_tag(vm, args, false)
}

fn elements_by_tag(vm: &mut Vm, args: &[JValue], include_self: bool) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let tag = jstr(vm, args[1])?;
    elements_matching(vm, doc, id, include_self, |n| {
        n.node_name().is_some_and(|t| t.eq_ignore_ascii_case(&tag))
    })
}

pub(crate) fn document_set_base_uri(vm: &mut Vm, args: &[JValue]) -> R {
    let base = jstr(vm, args[1])?;
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::JsoupDoc(doc) => {
            doc.base = Some(base);
            Ok(JValue::Null)
        }
        _ => Err(npe(vm)),
    }
}

pub(crate) fn element_append(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    node_ref_of(&doc.doc, id).append_html(html.as_str());
    Ok(args[0])
}

pub(crate) fn element_prepend(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    node_ref_of(&doc.doc, id).prepend_html(html.as_str());
    Ok(args[0])
}

pub(crate) fn element_dataset(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.doc;
    let mut entries = Vec::new();
    for a in node_ref_of(d, id).attrs() {
        let key = attr_display_name(&a);
        let key_lower = key.to_ascii_lowercase();
        if let Some(data_key) = key_lower.strip_prefix("data-") {
            let data_key = data_key.to_string();
            entries.push((new_str(vm, &data_key), new_str(vm, a.value.as_ref())));
        }
    }
    alloc(vm, "Ljava/util/HashMap;", Native::Map(entries))
}

pub(crate) fn element_replace_with(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let other_html = match payload(vm, args[1]) {
        Some(Native::JsoupElement { doc: odoc, id: oid }) => {
            node_ref_of(&odoc.doc, *oid).html().to_string()
        }
        Some(Native::JsoupDoc(odoc)) => odoc.doc.root().html().to_string(),
        Some(Native::Str(s)) => s.clone(),
        _ => return Err(npe(vm)),
    };
    node_ref_of(&doc.doc, id).replace_with_html(other_html.as_str());
    Ok(JValue::Null)
}

pub(crate) fn elements_not(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let sel = jstr(vm, args[1])?;
    if !selector_needs_custom(&sel) && select_selector(&sel).is_none() {
        return Err(iae(vm, format!("invalid selector {sel}")));
    }
    let d = &*doc.doc;
    let mut out = Vec::new();
    for id in &ids {
        let n = node_ref_of(d, *id);
        if !(n.is_element() && node_matches_selector(d, n, &sel)) {
            out.push(*id);
        }
    }
    jsoup_elements(vm, doc, out)
}

pub(crate) fn elements_next(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let d = &*doc.doc;
    let mut out = Vec::new();
    for id in &ids {
        if let Some(n) = node_ref_of(d, *id).next_element_sibling() {
            if !out.contains(&n.id) {
                out.push(n.id);
            }
        }
    }
    jsoup_elements(vm, doc, out)
}

pub(crate) fn element_get_elements_containing_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let needle = jstr(vm, args[1])?.to_lowercase();
    elements_matching(vm, doc, id, false, |n| {
        soup_text(*n).to_lowercase().contains(&needle)
    })
}

pub(crate) fn element_next_element_siblings(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.doc;
    let mut ids = Vec::new();
    let mut cur = node_ref_of(d, id).next_element_sibling();
    while let Some(n) = cur {
        ids.push(n.id);
        cur = n.next_element_sibling();
    }
    jsoup_elements(vm, doc, ids)
}

pub(crate) fn element_previous_element_siblings(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.doc;
    let mut ids = Vec::new();
    let mut cur = node_ref_of(d, id).prev_element_sibling();
    while let Some(n) = cur {
        ids.push(n.id);
        cur = n.prev_element_sibling();
    }
    jsoup_elements(vm, doc, ids)
}

pub(crate) fn elements_select_first(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let sel = jsoup_first_selector_arg(vm, args)?;
    for id in &ids {
        let hit = select_first_at(vm, doc.clone(), *id, &sel)?;
        if hit != JValue::Null {
            return Ok(hit);
        }
    }
    Ok(JValue::Null)
}

pub(crate) fn document_clone(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let html = doc.doc.html().to_string();
    let mut nd = JsoupDocRef::new(Document::from(html));
    nd.base = doc.base.clone();
    alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(nd))
}

pub(crate) fn document_select_xpath(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    log::warn!("jsoup selectXpath is not supported; returning empty Elements");
    jsoup_elements(vm, doc, Vec::new())
}

pub(crate) fn element_base_uri(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    Ok(new_str(vm, doc.base.as_deref().unwrap_or("")))
}

pub(crate) fn element_clone(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let frag = node_ref_of(&doc.doc, id).to_fragment();
    let refd = JsoupDocRef::new(frag);
    let cid = fragment_first_element(&refd.doc).ok_or_else(|| iae(vm, "clone failed"))?;
    alloc(
        vm,
        "Lorg/jsoup/nodes/Element;",
        Native::JsoupElement { doc: refd, id: cid },
    )
}

pub(crate) fn element_get_all_elements(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    elements_matching(vm, doc, id, true, |_| true)
}

pub(crate) fn element_set_html(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    node_ref_of(&doc.doc, id).set_html(html.as_str());
    Ok(args[0])
}

pub(crate) fn element_is(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let sel = jstr(vm, args[1])?;
    let d = &*doc.doc;
    let node = node_ref_of(d, id);
    let matched = node.is_element() && node_matches_selector(d, node, &sel);
    Ok(JValue::Int(i32::from(matched)))
}

pub(crate) fn element_normal_name(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let name = node_ref_of(&doc.doc, id)
        .node_name()
        .unwrap_or_default()
        .to_lowercase();
    Ok(new_str(vm, &name))
}

pub(crate) fn element_prepend_element(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let tag = jstr(vm, args[1])?;
    let frag = Document::fragment(format!("<{tag}></{tag}>"));
    let fid = fragment_first_element(&frag).ok_or_else(|| iae(vm, format!("bad tag {tag}")))?;
    let html = node_ref_of(&frag, fid).html().to_string();
    node_ref_of(&doc.doc, id).prepend_html(html.as_str());
    alloc(
        vm,
        "Lorg/jsoup/nodes/Element;",
        Native::JsoupElement {
            doc: JsoupDocRef::new(frag),
            id: fid,
        },
    )
}

pub(crate) fn element_tag(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let name = element_display_name(node_ref_of(&doc.doc, id));
    alloc(vm, "Lorg/jsoup/parser/Tag;", Native::Str(name))
}

pub(crate) fn tag_normal_name(vm: &mut Vm, args: &[JValue]) -> R {
    let s = match payload(vm, args[0]) {
        Some(Native::Str(s)) => s.clone(),
        _ => return Err(npe(vm)),
    };
    Ok(new_str(vm, &s.to_ascii_lowercase()))
}

pub(crate) fn elements_remove_first(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    match ids.first() {
        Some(id) => {
            node_ref_of(&doc.doc, *id).remove_from_parent();
            alloc(
                vm,
                "Lorg/jsoup/nodes/Element;",
                Native::JsoupElement { doc, id: *id },
            )
        }
        None => Ok(JValue::Null),
    }
}

// ---------------------------------------------------------------------------
// org.jsoup native table
// ---------------------------------------------------------------------------

pub(crate) const JSOUP_TABLE: &[NativeEntry] = &[
    ne!(
        "Lorg/jsoup/Jsoup;",
        "parse",
        "(Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/nodes/Document;",
        false,
        jsoup_parse_string
    ),
    ne!(
        "Lorg/jsoup/Jsoup;",
        "parse",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Document;",
        false,
        jsoup_parse_string_default
    ),
    ne!(
        "Lorg/jsoup/Jsoup;",
        "parseBodyFragment",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Document;",
        false,
        jsoup_parse_body_fragment
    ),
    ne!(
        "Lorg/jsoup/Jsoup;",
        "parseBodyFragment",
        "(Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/nodes/Document;",
        false,
        jsoup_parse_body_fragment
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "select",
        "(Ljava/lang/String;)Lorg/jsoup/select/Elements;",
        true,
        document_select
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "text",
        "()Ljava/lang/String;",
        true,
        document_text
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "location",
        "()Ljava/lang/String;",
        true,
        document_location
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "title",
        "()Ljava/lang/String;",
        true,
        document_title
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "select",
        "(Ljava/lang/String;)Lorg/jsoup/select/Elements;",
        true,
        element_select
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "selectFirst",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;",
        true,
        element_select_first
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "text",
        "()Ljava/lang/String;",
        true,
        element_text
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "data",
        "()Ljava/lang/String;",
        true,
        element_data
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "val",
        "()Ljava/lang/String;",
        true,
        element_val
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "attr",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        element_attr
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "absUrl",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        element_abs_url
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "parent",
        "()Lorg/jsoup/nodes/Element;",
        true,
        element_parent
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "parents",
        "()Lorg/jsoup/select/Elements;",
        true,
        element_parents
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "previousElementSibling",
        "()Lorg/jsoup/nodes/Element;",
        true,
        element_previous_sibling
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "nextElementSibling",
        "()Lorg/jsoup/nodes/Element;",
        true,
        element_next_sibling
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "children",
        "()Lorg/jsoup/select/Elements;",
        true,
        element_children
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "hasAttr",
        "(Ljava/lang/String;)Z",
        true,
        element_has_attr
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "className",
        "()Ljava/lang/String;",
        true,
        element_class_name
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "id",
        "()Ljava/lang/String;",
        true,
        element_id_attr
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "id",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;",
        true,
        element_set_id
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "tagName",
        "()Ljava/lang/String;",
        true,
        element_tag_name
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "isBlock",
        "()Z",
        true,
        element_is_block
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "ownText",
        "()Ljava/lang/String;",
        true,
        element_own_text
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "html",
        "()Ljava/lang/String;",
        true,
        element_html
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "outerHtml",
        "()Ljava/lang/String;",
        true,
        element_outer_html
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "first",
        "()Lorg/jsoup/nodes/Element;",
        true,
        elements_first
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "get",
        "(I)Lorg/jsoup/nodes/Element;",
        true,
        elements_get
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "get",
        "(I)Ljava/lang/Object;",
        true,
        elements_get
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "size",
        "()I",
        true,
        elements_size
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "isEmpty",
        "()Z",
        true,
        elements_is_empty
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "text",
        "()Ljava/lang/String;",
        true,
        elements_text
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "last",
        "()Lorg/jsoup/nodes/Element;",
        true,
        elements_last
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "eachText",
        "()Ljava/util/List;",
        true,
        elements_each_text
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "attr",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        elements_attr
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "eachAttr",
        "(Ljava/lang/String;)Ljava/util/List;",
        true,
        elements_each_attr
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "select",
        "(Ljava/lang/String;)Lorg/jsoup/select/Elements;",
        true,
        elements_select
    ),
    ne!(
        "Lorg/jsoup/parser/Parser;",
        "unescapeEntities",
        "(Ljava/lang/String;Z)Ljava/lang/String;",
        false,
        parser_unescape_entities
    ),
    ne!(
        "Lorg/jsoup/parser/Parser;",
        "xmlParser",
        "()Lorg/jsoup/parser/Parser;",
        false,
        xml_parser_factory
    ),
    ne!(
        "Lorg/jsoup/parser/Parser;",
        "htmlParser",
        "()Lorg/jsoup/parser/Parser;",
        false,
        parser_factory
    ),
    ne!(
        "Lorg/jsoup/nodes/Entities;",
        "unescape",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        entities_unescape
    ),
    ne!(
        "Lorg/jsoup/helper/Validate;",
        "notEmpty",
        "(Ljava/lang/String;)V",
        false,
        validate_not_empty
    ),
    ne!(
        "Lorg/jsoup/helper/Validate;",
        "notNull",
        "(Ljava/lang/Object;)V",
        false,
        validate_not_null
    ),
    ne!(
        "Lorg/jsoup/safety/Safelist;",
        "none",
        "()Lorg/jsoup/safety/Safelist;",
        false,
        safelist_none
    ),
    ne!(
        "Lorg/jsoup/select/QueryParser;",
        "parse",
        "(Ljava/lang/String;)Lorg/jsoup/select/Evaluator;",
        false,
        query_parser_parse
    ),
    ne!(
        "Lorg/jsoup/select/Collector;",
        "findFirst",
        "(Lorg/jsoup/select/Evaluator;Lorg/jsoup/nodes/Element;)Lorg/jsoup/nodes/Element;",
        false,
        collector_find_first
    ),
    ne!(
        "Lorg/jsoup/select/Evaluator;",
        "toString",
        "()Ljava/lang/String;",
        true,
        evaluator_to_string
    ),
    ne!(
        "Lorg/jsoup/select/Evaluator$Tag;",
        "<init>",
        "(Ljava/lang/String;)V",
        true,
        evaluator_init
    ),
    ne!(
        "Lorg/jsoup/select/Evaluator$Class;",
        "<init>",
        "(Ljava/lang/String;)V",
        true,
        evaluator_init
    ),
    ne!(
        "Lorg/jsoup/select/Evaluator$Id;",
        "<init>",
        "(Ljava/lang/String;)V",
        true,
        evaluator_init
    ),
    ne!(
        "Lorg/jsoup/nodes/TextNode;",
        "<init>",
        "(Ljava/lang/String;)V",
        true,
        textnode_init
    ),
    ne!(
        "Lorg/jsoup/nodes/TextNode;",
        "text",
        "()Ljava/lang/String;",
        true,
        textnode_text
    ),
    ne!(
        "Lorg/jsoup/nodes/TextNode;",
        "getWholeText",
        "()Ljava/lang/String;",
        true,
        textnode_whole_text
    ),
    ne!(
        "Lorg/jsoup/nodes/Attribute;",
        "getKey",
        "()Ljava/lang/String;",
        true,
        attribute_get_key
    ),
    ne!(
        "Lorg/jsoup/nodes/Attribute;",
        "getValue",
        "()Ljava/lang/String;",
        true,
        attribute_get_value
    ),
    ne!(
        "Lorg/jsoup/nodes/Attributes;",
        "asList",
        "()Ljava/util/List;",
        true,
        attributes_as_list
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "nodeName",
        "()Ljava/lang/String;",
        true,
        jsoup_node_name
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "nodeName",
        "()Ljava/lang/String;",
        true,
        jsoup_node_name
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "nodeName",
        "()Ljava/lang/String;",
        true,
        jsoup_node_name
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "wholeText",
        "()Ljava/lang/String;",
        true,
        element_whole_text
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "wholeText",
        "()Ljava/lang/String;",
        true,
        document_whole_text
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "wholeOwnText",
        "()Ljava/lang/String;",
        true,
        element_whole_own_text
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "hasClass",
        "(Ljava/lang/String;)Z",
        true,
        element_has_class
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "hasClass",
        "(Ljava/lang/String;)Z",
        true,
        elements_has_class
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "remove",
        "()Lorg/jsoup/select/Elements;",
        true,
        elements_remove
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "<init>",
        "()V",
        true,
        elements_init
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "child",
        "(I)Lorg/jsoup/nodes/Element;",
        true,
        element_child
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "body",
        "()Lorg/jsoup/nodes/Element;",
        true,
        document_body
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "head",
        "()Lorg/jsoup/nodes/Element;",
        true,
        document_head
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "select",
        "(Lorg/jsoup/select/Evaluator;)Lorg/jsoup/select/Elements;",
        true,
        element_select_eval
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "select",
        "(Lorg/jsoup/select/Evaluator;)Lorg/jsoup/select/Elements;",
        true,
        document_select_eval
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "selectFirst",
        "(Lorg/jsoup/select/Evaluator;)Lorg/jsoup/nodes/Element;",
        true,
        select_first_eval
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "selectFirst",
        "(Lorg/jsoup/select/Evaluator;)Lorg/jsoup/nodes/Element;",
        true,
        select_first_eval
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "nextSibling",
        "()Lorg/jsoup/nodes/Node;",
        true,
        element_next_sibling_node
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "closest",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;",
        true,
        element_closest
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "attr",
        "(Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/nodes/Element;",
        true,
        element_set_attr
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "attr",
        "(Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/select/Elements;",
        true,
        elements_set_attr
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "html",
        "()Ljava/lang/String;",
        true,
        elements_html
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "textNodes",
        "()Ljava/util/List;",
        true,
        element_text_nodes
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "childNodes",
        "()Ljava/util/List;",
        true,
        element_child_nodes
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "ownerDocument",
        "()Lorg/jsoup/nodes/Document;",
        true,
        element_owner_document
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "createElement",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;",
        true,
        document_create_element
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "clone",
        "()Lorg/jsoup/select/Elements;",
        true,
        elements_clone
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "attributes",
        "()Lorg/jsoup/nodes/Attributes;",
        true,
        element_attributes
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "remove",
        "()V",
        true,
        element_remove
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "classNames",
        "()Ljava/util/Set;",
        true,
        element_class_names
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "hasText",
        "()Z",
        true,
        elements_has_text
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "prepend",
        "(Ljava/lang/String;)Lorg/jsoup/select/Elements;",
        true,
        elements_prepend
    ),
    ne!(
        "Lorg/jsoup/Jsoup;",
        "parse",
        "(Ljava/lang/String;Ljava/lang/String;Lorg/jsoup/parser/Parser;)Lorg/jsoup/nodes/Document;",
        false,
        jsoup_parse_parser
    ),
    ne!(
        "Lorg/jsoup/Jsoup;",
        "clean",
        "(Ljava/lang/String;Lorg/jsoup/safety/Safelist;)Ljava/lang/String;",
        false,
        jsoup_clean
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "baseUri",
        "()Ljava/lang/String;",
        true,
        document_base_uri
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "baseUri",
        "()Ljava/lang/String;",
        true,
        element_base_uri
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "getElementById",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;",
        true,
        document_get_element_by_id
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "hasAttr",
        "(Ljava/lang/String;)Z",
        true,
        elements_has_attr
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "getElementsByClass",
        "(Ljava/lang/String;)Lorg/jsoup/select/Elements;",
        true,
        document_get_elements_by_class
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "getElementsByClass",
        "(Ljava/lang/String;)Lorg/jsoup/select/Elements;",
        true,
        element_get_elements_by_class
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "getElementsByTag",
        "(Ljava/lang/String;)Lorg/jsoup/select/Elements;",
        true,
        document_get_elements_by_tag
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "setBaseUri",
        "(Ljava/lang/String;)V",
        true,
        document_set_base_uri
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "append",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;",
        true,
        element_append
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "prepend",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;",
        true,
        element_prepend
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "dataset",
        "()Ljava/util/Map;",
        true,
        element_dataset
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "replaceWith",
        "(Lorg/jsoup/nodes/Node;)V",
        true,
        element_replace_with
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "not",
        "(Ljava/lang/String;)Lorg/jsoup/select/Elements;",
        true,
        elements_not
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "next",
        "()Lorg/jsoup/select/Elements;",
        true,
        elements_next
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "getElementsContainingText",
        "(Ljava/lang/String;)Lorg/jsoup/select/Elements;",
        true,
        element_get_elements_containing_text
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "nextElementSiblings",
        "()Lorg/jsoup/select/Elements;",
        true,
        element_next_element_siblings
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "previousElementSiblings",
        "()Lorg/jsoup/select/Elements;",
        true,
        element_previous_element_siblings
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "selectFirst",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;",
        true,
        elements_select_first
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "clone",
        "()Lorg/jsoup/nodes/Document;",
        true,
        document_clone
    ),
    ne!(
        "Lorg/jsoup/nodes/Document;",
        "selectXpath",
        "(Ljava/lang/String;)Lorg/jsoup/select/Elements;",
        true,
        document_select_xpath
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "clone",
        "()Lorg/jsoup/nodes/Element;",
        true,
        element_clone
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "getAllElements",
        "()Lorg/jsoup/select/Elements;",
        true,
        element_get_all_elements
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "html",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;",
        true,
        element_set_html
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "is",
        "(Ljava/lang/String;)Z",
        true,
        element_is
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "normalName",
        "()Ljava/lang/String;",
        true,
        element_normal_name
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "prependElement",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;",
        true,
        element_prepend_element
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "tag",
        "()Lorg/jsoup/parser/Tag;",
        true,
        element_tag
    ),
    ne!(
        "Lorg/jsoup/parser/Tag;",
        "normalName",
        "()Ljava/lang/String;",
        true,
        tag_normal_name
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "removeFirst",
        "()Ljava/lang/Object;",
        true,
        elements_remove_first
    ),
];

#[cfg(test)]
mod tests;
