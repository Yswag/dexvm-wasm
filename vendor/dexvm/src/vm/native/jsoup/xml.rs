//! jsoup `Parser.xmlParser()`: builds the tree without any HTML rules, so
//! `<link>` keeps its text and unknown elements stay where they are.

use super::unescape_entities;
use dom_query::{Document, NodeRef};

/// Marker stored in a QualName prefix so XML's original tag / attribute case
/// survives while dom_query still sees lowercased names for CSS matching.
/// html5ever's HTML serializer ignores the prefix field.
pub(super) const XML_ORIG_NAME_MARK: &str = "\u{1}dexvm:";

fn set_original_element_name(element: &NodeRef, original: &str) {
    let marked = format!("{XML_ORIG_NAME_MARK}{original}");
    element.update(|node| {
        if let dom_query::NodeData::Element(e) = &mut node.data {
            e.name.prefix = Some(marked.as_str().into());
        }
    });
}

fn set_original_attr_name(element: &NodeRef, lower_key: &str, original: &str) {
    let marked = format!("{XML_ORIG_NAME_MARK}{original}");
    element.update(|node| {
        if let dom_query::NodeData::Element(e) = &mut node.data {
            for a in &mut e.attrs {
                if a.name.local.as_ref() == lower_key {
                    a.name.prefix = Some(marked.as_str().into());
                }
            }
        }
    });
}

/// Names are stored lowercased for selector matching, with the original case
/// preserved in the prefix marker for jsoup tagName()/attributes(). A
/// namespace prefix stays part of the name (`media:content`).
pub(super) fn parse_xml(xml: &str) -> Document {
    let doc = Document::default();
    {
        let tree = &doc.tree;
        let mut open: Vec<(String, NodeRef)> = vec![(String::new(), tree.root())];
        let mut rest = xml.trim_start_matches('\u{feff}');
        while !rest.is_empty() {
            let parent = open.last().expect("root stays open").1;
            let Some(lt) = rest.find('<') else {
                append_text(parent, &unescape_entities(rest, false));
                break;
            };
            append_text(parent, &unescape_entities(&rest[..lt], false));
            let tag = &rest[lt..];
            if let Some(body) = tag.strip_prefix("<![CDATA[") {
                let (text, after) = split_at_marker(body, "]]>");
                append_text(parent, text);
                rest = after;
            } else if let Some(body) = tag.strip_prefix("<!--") {
                rest = split_at_marker(body, "-->").1;
            } else if let Some(body) = tag.strip_prefix("<?") {
                rest = split_at_marker(body, "?>").1;
            } else if let Some(body) = tag.strip_prefix("<!") {
                rest = skip_doctype(body);
            } else if let Some(body) = tag.strip_prefix("</") {
                let (name, after) = split_at_marker(body, ">");
                let name = name.trim().to_lowercase();
                // An end tag without a start tag is ignored.
                if let Some(at) = open.iter().skip(1).rposition(|(n, _)| *n == name) {
                    open.truncate(at + 1);
                }
                rest = after;
            } else if tag[1..].starts_with(|c: char| c.is_alphabetic() || c == '_') {
                let (name, attrs, closed, after) = start_tag(&tag[1..]);
                let lower = name.to_lowercase();
                let element = tree.new_element(&lower);
                if name != lower {
                    set_original_element_name(&element, &name);
                }
                for (key, value) in attrs {
                    let lower_key = key.to_lowercase();
                    element.set_attr(&lower_key, &value);
                    if key != lower_key {
                        set_original_attr_name(&element, &lower_key, &key);
                    }
                }
                parent.append_child(&element);
                if !closed {
                    open.push((lower, element));
                }
                rest = after;
            } else {
                append_text(parent, "<");
                rest = &tag[1..];
            }
        }
    }
    doc
}

fn append_text(parent: NodeRef, text: &str) {
    // The document itself holds no text, like in jsoup's `Document.text()`.
    if !text.is_empty() && (parent.is_element() || !text.trim().is_empty()) {
        let node = parent.tree.new_text(text);
        parent.append_child(&node);
    }
}

/// The text before `marker` and what follows it; an unclosed construct runs to
/// the end of the input.
fn split_at_marker<'a>(s: &'a str, marker: &str) -> (&'a str, &'a str) {
    s.split_once(marker).unwrap_or((s, ""))
}

/// Skips a doctype including its internal subset (`[ ... ]`).
fn skip_doctype(s: &str) -> &str {
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            '>' if depth <= 0 => return &s[i + 1..],
            _ => {}
        }
    }
    ""
}

type StartTag<'a> = (String, Vec<(String, String)>, bool, &'a str);

/// Parses `name attr="value" ... >` or `.../>`; `s` starts after the `<`.
fn start_tag(s: &str) -> StartTag<'_> {
    let end = |c: char| c.is_whitespace() || c == '>' || c == '/';
    let name_end = s.find(end).unwrap_or(s.len());
    let name = s[..name_end].to_string();
    let mut attrs = Vec::new();
    let mut rest = &s[name_end..];
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return (name, attrs, true, "");
        }
        if let Some(after) = rest.strip_prefix("/>") {
            return (name, attrs, true, after);
        }
        if let Some(after) = rest.strip_prefix('>') {
            return (name, attrs, false, after);
        }
        if let Some(after) = rest.strip_prefix(['/', '=']) {
            rest = after;
            continue;
        }
        let key_end = rest
            .find(|c: char| end(c) || c == '=')
            .unwrap_or(rest.len());
        let key = rest[..key_end].to_string();
        rest = rest[key_end..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            (value, rest) = match after.chars().next() {
                Some(quote @ ('"' | '\'')) => after[1..].split_once(quote).unwrap_or((&after[1..], "")),
                _ => after.split_at(
                    after
                        .find(|c: char| c.is_whitespace() || c == '>')
                        .unwrap_or(after.len()),
                ),
            };
        }
        attrs.push((key, unescape_entities(value, false)));
    }
}

/// Rewrites jsoup's `ns|tag` and `*|tag` for the CSS engine, which sees the
/// prefix as part of the element name.
pub(super) fn rewrite_namespaces(doc: &Document, selector: &str) -> String {
    let is_name = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let chars: Vec<char> = selector.chars().collect();
    let mut out = String::with_capacity(selector.len() + 16);
    let mut brackets = 0;
    let mut quote = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '[') => brackets += 1,
            (None, ']') => brackets -= 1,
            _ => {}
        }
        let separates = c == '|'
            && quote.is_none()
            && brackets == 0
            && chars.get(i + 1).is_some_and(|c| is_name(*c));
        if !separates {
            out.push(c);
            i += 1;
            continue;
        }
        let name: String = chars[i + 1..].iter().take_while(|c| is_name(**c)).collect();
        i += 1 + name.chars().count();
        if out.ends_with('*') {
            out.pop();
            let mut names = vec![name.clone()];
            for prefix in prefixes(doc) {
                names.push(format!("{prefix}\\:{name}"));
            }
            out.push_str(&format!(":is({})", names.join(", ")));
        } else {
            out.push_str("\\:");
            out.push_str(&name);
        }
    }
    out
}

fn prefixes(doc: &Document) -> Vec<String> {
    let mut found = Vec::new();
    for node in doc.root().descendants() {
        if let Some((prefix, _)) = node.node_name().as_deref().and_then(|n| n.split_once(':')) {
            if !found.iter().any(|p| p == prefix) {
                found.push(prefix.to_string());
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::super::{select_matches, soup_text};
    use super::*;

    fn texts(doc: &Document, selector: &str) -> Vec<String> {
        select_matches(doc, doc.root(), selector)
            .into_iter()
            .map(|id| soup_text(NodeRef::new(id, &doc.tree)))
            .collect()
    }

    #[test]
    fn rss_items_keep_link_text_and_cdata() {
        let doc = parse_xml(
            r#"<?xml version="1.0"?><!-- c --><rss><channel><link>https://a/</link>
            <item><title><![CDATA[One & <b>Two</b>]]></title><link>https://a/1?x=1&amp;y=2</link>
            <guid isPermaLink="false">https://a/?p=7</guid><media:content url="i.jpg"/></item>
            <item><title>Three</title><link/></item></channel></rss>"#,
        );
        assert_eq!(texts(&doc, "item > title"), ["One & <b>Two</b>", "Three"]);
        assert_eq!(texts(&doc, "item link"), ["https://a/1?x=1&y=2", ""]);
        let media = select_matches(&doc, doc.root(), "item media|content");
        assert_eq!(
            NodeRef::new(media[0], &doc.tree).attr("url").as_deref(),
            Some("i.jpg")
        );
    }

    #[test]
    fn names_ignore_case_and_any_namespace_matches() {
        let doc = parse_xml(
            "<!DOCTYPE p [<!ENTITY a \"b>\">]><opf:package><Scramble><Width>4</Width></Scramble>\
             <opf:item media-type='image/png' full-path=a.png>x</opf:item><item>y</item></nope></opf:package>",
        );
        assert_eq!(texts(&doc, "Scramble > Width"), ["4"]);
        assert_eq!(texts(&doc, "*|item"), ["x", "y"]);
        assert_eq!(texts(&doc, "*|item[media-type^=image/]"), ["x"]);
        assert_eq!(texts(&doc, "opf|item"), ["x"]);
    }

    #[test]
    fn malformed_input_terminates() {
        for xml in ["<", "<a", "<a b", "<a b=", "<a b='c", "</a>", "<![CDATA[x", "a < b", "<!x[", ""] {
            parse_xml(xml);
        }
    }
}