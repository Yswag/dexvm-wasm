//! jsoup `Parser.xmlParser()`: builds the tree without any HTML rules, so
//! `<link>` keeps its text and unknown elements stay where they are.

use super::html::print_attribute;
use super::unescape_entities;
use dom_query::{Document, NodeData, NodeRef};

/// Namespace of every element of a document from the XML parser; jsoup's HTML tag
/// properties do not apply to them.
pub(super) const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

/// Marker stored in a QualName prefix so XML's original tag / attribute case
/// survives while dom_query still sees lowercased names for CSS matching.
/// html5ever's HTML serializer ignores the prefix field.
pub(super) const XML_ORIG_NAME_MARK: &str = "\u{1}dexvm:";

/// A trailing slash records that the element was written as `<name/>`.
fn set_original_element_name(element: &NodeRef, original: &str, closed: bool) {
    let slash = if closed { "/" } else { "" };
    let marked = format!("{XML_ORIG_NAME_MARK}{original}{slash}");
    element.update(|node| {
        if let NodeData::Element(e) = &mut node.data {
            e.name.prefix = Some(marked.as_str().into());
            e.name.ns = XML_NS.into();
        }
    });
}

pub(super) fn is_self_closed(element: NodeRef) -> bool {
    let name = element.qual_name_ref();
    let prefix = name.as_ref().and_then(|name| name.prefix.as_ref());
    prefix.is_some_and(|prefix| prefix.ends_with('/'))
}

fn set_original_attr_name(element: &NodeRef, lower_key: &str, original: &str) {
    let marked = format!("{XML_ORIG_NAME_MARK}{original}");
    element.update(|node| {
        if let NodeData::Element(e) = &mut node.data {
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
                let (text, after) = split_at_marker(body, "-->");
                let contents = text.into();
                parent.append_child(&tree.create_node(NodeData::Comment { contents }));
                rest = after;
            } else if let Some(body) = tag.strip_prefix("<?") {
                let (text, after) = split_at_marker(body, "?>");
                let (name, attrs, ..) = start_tag(text);
                let mut contents = String::new();
                for (key, value) in attrs {
                    print_attribute(&key, &value, true, &mut contents);
                }
                parent.append_child(&tree.create_node(NodeData::ProcessingInstruction {
                    target: name.into(),
                    contents: contents.into(),
                }));
                rest = after;
            } else if let Some(body) = tag.strip_prefix("<!") {
                rest = skip_doctype(body);
                let text = body[..body.len() - rest.len()].trim_end_matches('>');
                if let Some(text) = text.strip_prefix("DOCTYPE") {
                    parent.append_child(&tree.create_node(NodeData::Doctype {
                        name: text.trim().into(),
                        public_id: "".into(),
                        system_id: "".into(),
                    }));
                }
            } else if let Some(body) = tag.strip_prefix("</") {
                let (name, after) = split_at_marker(body, ">");
                let name = name.trim();
                // An end tag without a start tag is ignored.
                if let Some(at) = open.iter().skip(1).rposition(|(n, _)| n == name) {
                    open.truncate(at + 1);
                }
                rest = after;
            } else if tag[1..].starts_with(|c: char| c.is_alphabetic() || c == '_') {
                let (name, attrs, closed, after) = start_tag(&tag[1..]);
                let lower = name.to_lowercase();
                let element = tree.new_element(&lower);
                set_original_element_name(&element, &name, closed);
                for (key, value) in attrs {
                    let lower_key = key.to_lowercase();
                    element.set_attr(&lower_key, &value);
                    if key != lower_key {
                        set_original_attr_name(&element, &lower_key, &key);
                    }
                }
                parent.append_child(&element);
                if !closed {
                    open.push((name, element));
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
    if !text.is_empty() {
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

#[cfg(test)]
mod tests {
    use super::super::{select_matches, soup_text, JsoupDocRef};
    use super::*;

    fn texts(doc: &JsoupDocRef, selector: &str) -> Vec<String> {
        select_matches(doc, doc.doc.root(), selector)
            .unwrap()
            .into_iter()
            .map(|id| soup_text(NodeRef::new(id, &doc.doc.tree)))
            .collect()
    }

    fn parsed(xml: &str) -> JsoupDocRef {
        JsoupDocRef::new(parse_xml(xml))
    }

    #[test]
    fn rss_items_keep_link_text_and_cdata() {
        let doc = parsed(
            r#"<?xml version="1.0"?><!-- c --><rss><channel><link>https://a/</link>
            <item><title><![CDATA[One & <b>Two</b>]]></title><link>https://a/1?x=1&amp;y=2</link>
            <guid isPermaLink="false">https://a/?p=7</guid><media:content url="i.jpg"/></item>
            <item><title>Three</title><link/></item></channel></rss>"#,
        );
        assert_eq!(texts(&doc, "item > title"), ["One & <b>Two</b>", "Three"]);
        assert_eq!(texts(&doc, "item link"), ["https://a/1?x=1&y=2", ""]);
        let media = select_matches(&doc, doc.doc.root(), "item media|content").unwrap();
        assert_eq!(
            NodeRef::new(media[0], &doc.doc.tree).attr("url").as_deref(),
            Some("i.jpg")
        );
    }

    #[test]
    fn names_ignore_case_and_any_namespace_matches() {
        let doc = parsed(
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