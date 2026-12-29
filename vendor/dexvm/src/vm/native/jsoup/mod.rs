//! org.jsoup host shims: html5ever's DOM (dom_query) with jsoup's selectors,
//! text rules and printer.

use super::*;
use dom_query::{Document, NodeId, NodeRef};
use std::collections::HashSet;

mod html;
mod select;
mod xml;

use html::{inner_html, java_trim, outer_html, soup_own_text, soup_text, whole_own_text, whole_text_of};

use crate::vm::object::JsoupDocRef;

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
                return original.trim_end_matches('/').to_string();
            }
        }
        let local: &str = q.local.as_ref();
        return local.to_string();
    }
    "#root".to_string()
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

fn element_sibling_index(node: NodeRef) -> usize {
    let mut idx = 0usize;
    let mut cur = node.prev_element_sibling();
    while let Some(prev) = cur {
        idx += 1;
        cur = prev.prev_element_sibling();
    }
    idx
}

/// The matches among `root` and its descendants, in document order.
fn select_matches(doc: &JsoupDocRef, root: NodeRef, selector: &str) -> Result<Vec<NodeId>, String> {
    let eval = select::parse(selector)?;
    let query = select::Query::new(doc, &eval);
    let root = node_ref_of(&doc.doc, root.id);
    let ids = query.select(root).map(|node| node.id).collect();
    Ok(ids)
}

fn parse_selector(vm: &mut Vm, selector: &str) -> Result<select::Eval, NatErr> {
    select::parse(selector).map_err(|message| {
        let class = match selector.is_empty() {
            true => "Lorg/jsoup/helper/ValidationException;",
            false => "Lorg/jsoup/select/Selector$SelectorParseException;",
        };
        NatErr::Throw(vm.throwable_of(class, message))
    })
}

/// The object for a node of `doc`.
pub(crate) fn node_value(vm: &mut Vm, doc: &JsoupDocRef, id: NodeId) -> R {
    let node = node_ref_of(&doc.doc, id);
    let class = if node.is_element() {
        "Lorg/jsoup/nodes/Element;"
    } else if html::is_data_text(node) {
        "Lorg/jsoup/nodes/DataNode;"
    } else if node.is_text() {
        "Lorg/jsoup/nodes/TextNode;"
    } else if node.is_comment() {
        "Lorg/jsoup/nodes/Comment;"
    } else if node.is_doctype() {
        "Lorg/jsoup/nodes/DocumentType;"
    } else if node.is_document() || node.is_fragment() {
        let document = Native::JsoupDoc(doc.clone());
        return alloc(vm, "Lorg/jsoup/nodes/Document;", document);
    } else {
        "Lorg/jsoup/nodes/XmlDeclaration;"
    };
    let doc = doc.clone();
    alloc(vm, class, Native::JsoupElement { doc, id })
}

fn node_or_null(vm: &mut Vm, doc: &JsoupDocRef, id: Option<NodeId>) -> R {
    match id {
        Some(id) => node_value(vm, doc, id),
        None => Ok(JValue::Null),
    }
}

/// html5ever keeps the contents of a `<template>` apart; jsoup has them as
/// ordinary children.
fn unwrap_templates(doc: &Document) {
    let mut pending = vec![doc.root().id];
    while let Some(id) = pending.pop() {
        for node in node_ref_of(doc, id).descendants() {
            let contents = node.element_ref().and_then(|e| e.template_contents);
            if let Some(contents) = contents {
                doc.tree.reparent_children_of(&contents, Some(node.id));
                node.update(|n| {
                    if let dom_query::NodeData::Element(e) = &mut n.data {
                        e.template_contents = None;
                    }
                });
                pending.push(node.id);
            }
        }
    }
}

fn parse_document(vm: &mut Vm, html: String, uri: String) -> R {
    let doc = Document::from(html);
    unwrap_templates(&doc);
    new_document(vm, doc, uri)
}

/// A document whose URLs resolve against its first `<base href>`, if any.
fn new_document(vm: &mut Vm, doc: Document, uri: String) -> R {
    let mut doc = JsoupDocRef::new(doc);
    doc.location = uri.clone();
    doc.base = uri;
    let base = doc
        .doc
        .root()
        .descendants_it()
        .filter(|node| node.has_name("base"))
        .filter_map(|node| attr_value_ci(node, "href"))
        .map(|href| jsoup_abs_attr(&doc, &href))
        .find(|href| !href.is_empty());
    if let Some(base) = base {
        doc.base = base;
    }
    alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(doc))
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
    let uri = match payload(vm, *request) {
        Some(Native::Request { url, .. }) => url.clone(),
        _ => String::new(),
    };
    parse_document(vm, text, uri)
}

/// `Jsoup.parse(html, baseUri)`.
pub(crate) fn jsoup_parse_string(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[0])?;
    let base = jstr(vm, args[1])?;
    parse_document(vm, text, base)
}

/// `Jsoup.parse(stream, charsetName, baseUri[, parser])`.
fn jsoup_parse_stream(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(bytes) = kotlin::io::stream_bytes_of(vm, args[0]) else {
        return Err(npe(vm));
    };
    let charset = match args[1].is_null_ref() {
        true => None,
        false => Some(jstr(vm, args[1])?),
    };
    let text = decode_html(&bytes, charset.as_deref());
    let text = new_str(vm, &text);
    match args.get(3) {
        Some(parser) => jsoup_parse_parser(vm, &[text, args[2], *parser]),
        None => jsoup_parse_string(vm, &[text, args[2]]),
    }
}

/// `Parser.parseInput(html, baseUri)`.
fn parser_parse_input(vm: &mut Vm, args: &[JValue]) -> R {
    jsoup_parse_parser(vm, &[args[1], args[2], args[0]])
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
    element_select_impl(vm, args, selector)
}

pub(crate) fn document_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc,) = (doc_of(vm, args[0])?,);
    let root = doc.doc.root();
    let text = soup_text(root);
    Ok(vm.alloc_string(&text))
}

pub(crate) fn document_location(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    Ok(vm.alloc_string(&doc.location))
}

pub(crate) fn document_title(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let head = doc.doc.head().unwrap_or(doc.doc.root());
    let title = head.descendants_it().find(|node| node.has_name("title"));
    let mut text = String::new();
    if let Some(title) = title {
        html::append_normalised(&soup_text(title), &mut text, true);
    }
    Ok(vm.alloc_string(java_trim(&text)))
}

pub(crate) fn element_select(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = jsoup_first_selector_arg(vm, args)?;
    element_select_impl(vm, args, selector)
}

fn element_select_impl(vm: &mut Vm, args: &[JValue], selector: String) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let eval = parse_selector(vm, &selector)?;
    let ids = {
        let query = select::Query::new(&doc, &eval);
        let ids = query.select(node_ref_of(&doc.doc, id)).map(|node| node.id);
        ids.collect()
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
    let eval = parse_selector(vm, selector)?;
    let found = {
        let query = select::Query::new(&doc, &eval);
        let first = query.select(node_ref_of(&doc.doc, node)).next();
        first.map(|node| node.id)
    };
    node_or_null(vm, &doc, found)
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
    let (doc, id) = element_payload(vm, args[0])?;
    let data = select::data_of(node_ref_of(&doc.doc, id));
    Ok(vm.alloc_string(&data))
}

pub(crate) fn element_val(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let node = node_ref_of(&doc.doc, id);
    let value = match node.has_name("textarea") {
        true => soup_text(node),
        false => attr_value_ci(node, "value").unwrap_or_default(),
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

fn element_set_id(vm: &mut Vm, args: &[JValue]) -> R {
    let key = new_str(vm, "id");
    element_set_attr(vm, &[args[0], key, args[1]])
}

/// The absolute URL of an attribute value, empty if there is no base to resolve
/// against. Whitespace around the value is dropped, as `java.net.URL` does.
fn jsoup_abs_attr(doc: &JsoupDocRef, raw: &str) -> String {
    let raw = java_trim(raw);
    let scheme = raw.split(['/', '?', '#']).next().unwrap_or("");
    if !doc.base.contains("://") && !scheme.contains(':') {
        return String::new();
    }
    resolve_url(&doc.base, raw)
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
    let (doc, id) = element_payload(vm, args[0])?;
    let parent = node_ref_of(&doc.doc, id).parent().map(|node| node.id);
    node_or_null(vm, &doc, parent)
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
    let (doc, id) = element_payload(vm, args[0])?;
    let previous = node_ref_of(&doc.doc, id).prev_element_sibling();
    let previous = previous.map(|node| node.id);
    node_or_null(vm, &doc, previous)
}

fn element_next_sibling(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let next = node_ref_of(&doc.doc, id).next_element_sibling();
    let next = next.map(|node| node.id);
    node_or_null(vm, &doc, next)
}

pub(crate) fn element_abs_url(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let name = jsoup_first_selector_arg(vm, args)?;
    let url = match attr_value_ci(node_ref_of(&doc.doc, id), &name) {
        Some(value) => jsoup_abs_attr(&doc, &value),
        None => String::new(),
    };
    Ok(vm.alloc_string(&url))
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

pub(crate) fn element_is_block(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let block = html::is_block(node_ref_of(&doc.doc, id));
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
    let (doc, id) = element_payload(vm, args[0])?;
    let html = inner_html(node_ref_of(&doc.doc, id));
    Ok(vm.alloc_string(&html))
}

pub(crate) fn element_outer_html(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::Str(text)) = payload(vm, args[0]) {
        // A text node without a document.
        let doc = Document::default();
        let html = outer_html(doc.tree.new_text(text.as_str()));
        return Ok(vm.alloc_string(&html));
    }
    let (doc, id) = element_payload(vm, args[0])?;
    let html = outer_html(node_ref_of(&doc.doc, id));
    Ok(vm.alloc_string(&html))
}

pub(crate) fn elements_first(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    node_or_null(vm, &doc, ids.first().copied())
}

pub(crate) fn elements_get(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let idx = int_of(vm, args[1]);
    match ids.get(idx as usize) {
        Some(id) => node_value(vm, &doc, *id),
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
    let (doc, ids) = elements_payload(vm, args[0])?;
    node_or_null(vm, &doc, ids.last().copied())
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
    let (doc, ids) = elements_payload(vm, args[0])?;
    let selector = jsoup_first_selector_arg(vm, args)?;
    let eval = parse_selector(vm, &selector)?;
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for id in &ids {
        let query = select::Query::new(&doc, &eval);
        let found = query.select(node_ref_of(&doc.doc, *id));
        out.extend(found.map(|node| node.id).filter(|id| seen.insert(*id)));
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
            .map(|c| format!(".{}", select::escape_identifier(c)))
            .collect::<Vec<_>>()
            .join(""))
    } else if desc.as_deref().is_some_and(|d| d.ends_with("$Id;")) {
        Ok(format!("#{}", select::escape_identifier(s)))
    } else {
        Ok(s.clone())
    }
}

fn attribute_alloc(vm: &mut Vm, key: &str, value: &str) -> R {
    let k = new_str(vm, key);
    let v = new_str(vm, value);
    alloc(vm, "Lorg/jsoup/nodes/Attribute;", Native::Pair(k, v))
}

/// A copy of the document, to detach clones of its nodes from.
fn copy_of(doc: &JsoupDocRef) -> JsoupDocRef {
    let mut copy = JsoupDocRef::new((*doc.doc).clone());
    copy.location = doc.location.clone();
    copy.base = doc.base.clone();
    copy
}

/// The topmost ancestor, which selectors are evaluated from.
fn top_of(node: NodeRef) -> NodeRef {
    node.ancestors_it(None).last().unwrap_or(node)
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
    let selector = jstr(vm, args[0])?;
    parse_selector(vm, &selector)?;
    alloc(vm, "Lorg/jsoup/select/Evaluator;", Native::Str(selector))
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

/// The text of a text node, data node or comment.
fn node_text(vm: &mut Vm, node: JValue) -> Result<String, NatErr> {
    match payload(vm, node) {
        Some(Native::Str(text)) => Ok(text.clone()),
        Some(Native::JsoupElement { doc, id }) => {
            let node = node_ref_of(&doc.doc, *id);
            Ok(match node.is_comment() {
                true => html::comment_text(node),
                false => node.text().to_string(),
            })
        }
        _ => Err(npe(vm)),
    }
}

/// jsoup `TextNode.text()`: whitespace collapsed to single spaces, not trimmed.
pub(crate) fn textnode_text(vm: &mut Vm, args: &[JValue]) -> R {
    let mut out = String::new();
    html::append_normalised(&node_text(vm, args[0])?, &mut out, false);
    Ok(new_str(vm, &out))
}

pub(crate) fn textnode_whole_text(vm: &mut Vm, args: &[JValue]) -> R {
    let text = node_text(vm, args[0])?;
    Ok(new_str(vm, &text))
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
    let name = match payload(vm, args[0]) {
        Some(Native::JsoupElement { doc, id }) => {
            let node = node_ref_of(&doc.doc, *id);
            if node.is_element() {
                element_display_name(node)
            } else if html::is_data_text(node) {
                "#data".into()
            } else if node.is_text() {
                "#text".into()
            } else if node.is_comment() {
                "#comment".into()
            } else if node.is_doctype() {
                "#doctype".into()
            } else {
                "#declaration".into()
            }
        }
        Some(Native::JsoupDoc(_)) => "#document".to_string(),
        Some(Native::Str(_)) => "#text".to_string(),
        _ => return Err(npe(vm)),
    };
    Ok(new_str(vm, &name))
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
    let text = whole_own_text(node_ref_of(&doc.doc, id));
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
        Some(kid) => node_value(vm, &doc, kid.id),
        None => Err(aioobe(vm, idx, kids.len() as i32)),
    }
}

pub(crate) fn document_body(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let body = doc.doc.body().map(|node| node.id);
    node_or_null(vm, &doc, body)
}

pub(crate) fn document_head(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let head = doc.doc.head().map(|node| node.id);
    node_or_null(vm, &doc, head)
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
    let next = node_ref_of(&doc.doc, id).next_sibling();
    let next = next.map(|node| node.id);
    node_or_null(vm, &doc, next)
}

pub(crate) fn element_closest(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let selector = jstr(vm, args[1])?;
    let eval = parse_selector(vm, &selector)?;
    let found = {
        let query = select::Query::new(&doc, &eval);
        let node = node_ref_of(&doc.doc, id);
        let mut chain = std::iter::once(node).chain(node.ancestors_it(None));
        let found = chain.find(|n| query.matches(top_of(node), *n));
        found.map(|n| n.id)
    };
    node_or_null(vm, &doc, found)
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
        .map(|id| inner_html(node_ref_of(d, *id)))
        .collect();
    Ok(new_str(vm, &html.join("\n")))
}

pub(crate) fn element_text_nodes(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let children = node_ref_of(&doc.doc, id).children();
    let items = children
        .iter()
        .filter(|c| c.is_text() && !html::is_data_text(**c))
        .map(|c| node_value(vm, &doc, c.id))
        .collect::<Result<Vec<_>, _>>()?;
    list_alloc(vm, items)
}

pub(crate) fn element_child_nodes(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let children = node_ref_of(&doc.doc, id).children();
    let items = children
        .iter()
        .map(|c| node_value(vm, &doc, c.id))
        .collect::<Result<Vec<_>, _>>()?;
    list_alloc(vm, items)
}

pub(crate) fn element_owner_document(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(doc))
}

pub(crate) fn document_create_element(vm: &mut Vm, args: &[JValue]) -> R {
    let mut doc = doc_of(vm, args[0])?;
    let tag = jstr(vm, args[1])?;
    let fresh = Document::default();
    let id = fresh.tree.new_element(&tag).id;
    doc.doc = std::rc::Rc::new(fresh);
    node_value(vm, &doc, id)
}

/// Every element is cloned on its own, except for one inside another selected
/// element, which stays part of that clone.
pub(crate) fn elements_clone(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let copy = copy_of(&doc);
    for id in &ids {
        let node = node_ref_of(&copy.doc, *id);
        if !node.ancestors_it(None).any(|a| ids.contains(&a.id)) {
            node.remove_from_parent();
        }
    }
    jsoup_elements(vm, copy, ids)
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
    let has = ids
        .iter()
        .any(|id| !soup_text(node_ref_of(&doc.doc, *id)).is_empty());
    Ok(JValue::Int(i32::from(has)))
}

pub(crate) fn elements_prepend(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    let d = &*doc.doc;
    for id in &ids {
        node_ref_of(d, *id).prepend_html(html.as_str());
    }
    unwrap_templates(d);
    Ok(args[0])
}

pub(crate) fn jsoup_parse_parser(vm: &mut Vm, args: &[JValue]) -> R {
    if !matches!(payload(vm, args[2]), Some(Native::Str(_))) {
        return jsoup_parse_string(vm, &[args[0], args[1]]);
    }
    let text = jstr(vm, args[0])?;
    let base = jstr(vm, args[1])?;
    let mut doc = JsoupDocRef::new(xml::parse_xml(&text));
    doc.location = base.clone();
    doc.base = base;
    alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(doc))
}

/// `Jsoup.clean(html, Safelist.none())`, the only safelist there is: the text
/// without any tags.
pub(crate) fn jsoup_clean(vm: &mut Vm, args: &[JValue]) -> R {
    let dirty = Document::from(jstr(vm, args[0])?);
    unwrap_templates(&dirty);
    let clean = Document::from("");
    let (Some(from), Some(to)) = (dirty.body(), clean.body()) else {
        return Ok(new_str(vm, ""));
    };
    for node in from.descendants_it() {
        if node.is_text() && !html::is_data_text(node) {
            to.append_child(&clean.tree.new_text(node.text()));
        }
    }
    Ok(new_str(vm, &inner_html(to)))
}

pub(crate) fn document_base_uri(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    Ok(new_str(vm, &doc.base))
}

pub(crate) fn document_get_element_by_id(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let want = jstr(vm, args[1])?;
    let mut nodes = doc.doc.root().descendants_it();
    let found = nodes.find(|node| node.id_attr().as_deref() == Some(want.as_str()));
    let found = found.map(|node| node.id);
    node_or_null(vm, &doc, found)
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
            doc.base = base;
            Ok(JValue::Null)
        }
        _ => Err(npe(vm)),
    }
}

pub(crate) fn element_append(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    node_ref_of(&doc.doc, id).append_html(html.as_str());
    unwrap_templates(&doc.doc);
    Ok(args[0])
}

pub(crate) fn element_prepend(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    node_ref_of(&doc.doc, id).prepend_html(html.as_str());
    unwrap_templates(&doc.doc);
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
    let node = node_ref_of(&doc.doc, id);
    match payload(vm, args[1]) {
        Some(Native::JsoupElement { doc: other, id }) if std::rc::Rc::ptr_eq(&doc.doc, &other.doc) => {
            node.replace_with(id);
        }
        Some(Native::JsoupElement { doc: other, id }) => {
            node.replace_with_html(html::raw_html(node_ref_of(&other.doc, *id)));
        }
        Some(Native::Str(text)) => node.replace_with(&doc.doc.tree.new_text(text.as_str())),
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) fn elements_not(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let selector = jstr(vm, args[1])?;
    let eval = parse_selector(vm, &selector)?;
    let mut out = ids;
    out.retain(|id| {
        let node = node_ref_of(&doc.doc, *id);
        !select::Query::new(&doc, &eval).matches(node, node)
    });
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
    elements_matching(vm, doc, id, true, |n| {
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
    let doc = copy_of(&doc_of(vm, args[0])?);
    alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(doc))
}

pub(crate) fn document_select_xpath(vm: &mut Vm, _args: &[JValue]) -> R {
    Err(uoe(vm, "jsoup XPath selectors are not supported"))
}

pub(crate) fn element_base_uri(vm: &mut Vm, args: &[JValue]) -> R {
    document_base_uri(vm, args)
}

pub(crate) fn element_clone(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let copy = copy_of(&doc);
    node_ref_of(&copy.doc, id).remove_from_parent();
    node_value(vm, &copy, id)
}

pub(crate) fn element_get_all_elements(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    elements_matching(vm, doc, id, true, |_| true)
}

pub(crate) fn element_set_html(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    node_ref_of(&doc.doc, id).set_html(html.as_str());
    unwrap_templates(&doc.doc);
    Ok(args[0])
}

pub(crate) fn element_is(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let selector = jstr(vm, args[1])?;
    let eval = parse_selector(vm, &selector)?;
    let node = node_ref_of(&doc.doc, id);
    let matched = select::Query::new(&doc, &eval).matches(top_of(node), node);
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
    let child = doc.doc.tree.new_element(&tag).id;
    node_ref_of(&doc.doc, id).prepend_child(&child);
    node_value(vm, &doc, child)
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
    if let Some(id) = ids.first() {
        node_ref_of(&doc.doc, *id).remove_from_parent();
    }
    node_or_null(vm, &doc, ids.first().copied())
}

fn node_previous_sibling(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let previous = node_ref_of(&doc.doc, id).prev_sibling();
    let previous = previous.map(|node| node.id);
    node_or_null(vm, &doc, previous)
}

fn node_equals(vm: &mut Vm, args: &[JValue]) -> R {
    let same = match (payload(vm, args[0]), payload(vm, args[1])) {
        (Some(a), Some(b)) => match (doc_of_payload(a), doc_of_payload(b)) {
            (Some(x), Some(y)) => {
                std::rc::Rc::ptr_eq(&x.doc, &y.doc) && element_id_of(a) == element_id_of(b)
            }
            _ => args[0] == args[1],
        },
        _ => false,
    };
    Ok(JValue::Int(i32::from(same)))
}

fn node_hash(vm: &mut Vm, args: &[JValue]) -> R {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    if let Ok((doc, id)) = element_payload(vm, args[0]) {
        std::rc::Rc::as_ptr(&doc.doc).hash(&mut hasher);
        id.hash(&mut hasher);
    } else if let JValue::Obj(id) = args[0] {
        id.hash(&mut hasher);
    }
    Ok(JValue::Int(hasher.finish() as i32))
}

/// `before(html)` and `after(html)`.
fn insert_sibling_html(vm: &mut Vm, args: &[JValue], after: bool) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    let node = node_ref_of(&doc.doc, id);
    if node.parent().is_none() {
        return Err(iae(vm, "Object must not be null"));
    }
    match after {
        true => node.after_html(html),
        false => node.before_html(html),
    }
    unwrap_templates(&doc.doc);
    Ok(args[0])
}

fn node_before(vm: &mut Vm, args: &[JValue]) -> R {
    insert_sibling_html(vm, args, false)
}

fn node_after(vm: &mut Vm, args: &[JValue]) -> R {
    insert_sibling_html(vm, args, true)
}

fn element_sibling_elements(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let parent = node_ref_of(&doc.doc, id).parent();
    let siblings = parent.map(|p| p.element_children()).unwrap_or_default();
    let ids = siblings.iter().map(|n| n.id).filter(|n| *n != id).collect();
    jsoup_elements(vm, doc, ids)
}

fn elements_outer_html(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let html: Vec<String> = ids
        .iter()
        .map(|id| outer_html(node_ref_of(&doc.doc, *id)))
        .collect();
    Ok(new_str(vm, &html.join("\n")))
}

fn attributes_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::List(items)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    let list = list_alloc(vm, items.clone())?;
    super::list_iterator(vm, &[list])
}

fn attributes_html(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::List(items)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    let mut out = String::new();
    for item in items.clone() {
        let Some(Native::Pair(key, value)) = payload(vm, item) else {
            continue;
        };
        let (key, value) = (*key, *value);
        html::print_attribute(&jstr(vm, key)?, &jstr(vm, value)?, false, &mut out);
    }
    Ok(new_str(vm, &out))
}

// ---------------------------------------------------------------------------
// org.jsoup native table
// ---------------------------------------------------------------------------

pub(crate) const JSOUP_TABLE: &[NativeEntry] = &[
    ne!(
        "Lorg/jsoup/Jsoup;",
        "parse",
        "(Ljava/io/InputStream;Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/nodes/Document;",
        false,
        jsoup_parse_stream
    ),
    ne!(
        "Lorg/jsoup/Jsoup;",
        "parse",
        "(Ljava/io/InputStream;Ljava/lang/String;Ljava/lang/String;Lorg/jsoup/parser/Parser;)Lorg/jsoup/nodes/Document;",
        false,
        jsoup_parse_stream
    ),
    ne!(
        "Lorg/jsoup/parser/Parser;",
        "parseInput",
        "(Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/nodes/Document;",
        true,
        parser_parse_input
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "equals",
        "(Ljava/lang/Object;)Z",
        true,
        node_equals
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "hashCode",
        "()I",
        true,
        node_hash
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "toString",
        "()Ljava/lang/String;",
        true,
        element_outer_html
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "outerHtml",
        "()Ljava/lang/String;",
        true,
        element_outer_html
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "attr",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        element_attr
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "hasAttr",
        "(Ljava/lang/String;)Z",
        true,
        element_has_attr
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "absUrl",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        element_abs_url
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "childNodes",
        "()Ljava/util/List;",
        true,
        element_child_nodes
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "parent",
        "()Lorg/jsoup/nodes/Node;",
        true,
        element_parent
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "parentNode",
        "()Lorg/jsoup/nodes/Node;",
        true,
        element_parent
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "nextSibling",
        "()Lorg/jsoup/nodes/Node;",
        true,
        element_next_sibling_node
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "previousSibling",
        "()Lorg/jsoup/nodes/Node;",
        true,
        node_previous_sibling
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "remove",
        "()V",
        true,
        element_remove
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "before",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Node;",
        true,
        node_before
    ),
    ne!(
        "Lorg/jsoup/nodes/Node;",
        "after",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Node;",
        true,
        node_after
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "before",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;",
        true,
        node_before
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "after",
        "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;",
        true,
        node_after
    ),
    ne!(
        "Lorg/jsoup/nodes/Element;",
        "siblingElements",
        "()Lorg/jsoup/select/Elements;",
        true,
        element_sibling_elements
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "outerHtml",
        "()Ljava/lang/String;",
        true,
        elements_outer_html
    ),
    ne!(
        "Lorg/jsoup/select/Elements;",
        "toString",
        "()Ljava/lang/String;",
        true,
        elements_outer_html
    ),
    ne!(
        "Lorg/jsoup/nodes/Attributes;",
        "toString",
        "()Ljava/lang/String;",
        true,
        attributes_html
    ),
    ne!("Lorg/jsoup/nodes/Attributes;", "iterator", "()Ljava/util/Iterator;", true, attributes_iterator),
    ne!(
        "Lorg/jsoup/nodes/Attributes;",
        "html",
        "()Ljava/lang/String;",
        true,
        attributes_html
    ),
    ne!(
        "Lorg/jsoup/nodes/Comment;",
        "getData",
        "()Ljava/lang/String;",
        true,
        textnode_whole_text
    ),
    ne!(
        "Lorg/jsoup/nodes/DataNode;",
        "getWholeData",
        "()Ljava/lang/String;",
        true,
        textnode_whole_text
    ),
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
