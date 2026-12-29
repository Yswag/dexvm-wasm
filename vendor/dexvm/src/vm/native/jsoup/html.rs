//! jsoup's tag properties, text extraction and pretty printer (1.22).

use super::*;
use dom_query::NodeData;

const HTML_NS: &str = "http://www.w3.org/1999/xhtml";
const SVG_NS: &str = "http://www.w3.org/2000/svg";
const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";

const BLOCK_TAGS: &[&str] = &[
    "html", "head", "body", "frameset", "script", "noscript", "style", "meta", "link", "title",
    "frame", "noframes", "section", "nav", "aside", "hgroup", "header", "footer", "p", "h1", "h2",
    "h3", "h4", "h5", "h6", "dialog", "search", "ul", "ol", "pre", "div", "blockquote", "hr",
    "address", "figure", "figcaption", "form", "fieldset", "dl", "dt", "dd", "li", "table",
    "caption", "thead", "tfoot", "tbody", "colgroup", "col", "tr", "th", "td", "details", "menu",
    "plaintext", "template", "article", "main", "center", "dir", "applet", "marquee", "listing",
];
const INLINE_TAGS: &[&str] = &[
    "object", "base", "font", "tt", "i", "b", "u", "big", "small", "em", "strong", "dfn", "code",
    "samp", "kbd", "var", "cite", "abbr", "time", "acronym", "mark", "ruby", "rt", "rp", "rtc", "a",
    "img", "wbr", "map", "q", "sub", "sup", "bdo", "iframe", "embed", "span", "input", "select",
    "textarea", "label", "audio", "video", "canvas", "optgroup", "option", "legend", "datalist",
    "keygen", "output", "progress", "meter", "area", "param", "source", "track", "summary",
    "command", "device", "basefont", "bgsound", "menuitem", "data", "bdi", "s", "strike", "nobr",
    "ins", "del", "button", "picture", "slot", "rb", "br", "noembed", "xmp",
];
/// Block tags whose inline children stay on the same line.
const INLINE_CONTAINERS: &[&str] = &[
    "title", "p", "h1", "h2", "h3", "h4", "h5", "h6", "pre", "address", "li", "th", "td", "script",
    "style",
];
const VOID_TAGS: &[&str] = &[
    "meta", "link", "base", "frame", "img", "br", "wbr", "embed", "hr", "input", "keygen", "col",
    "command", "device", "area", "basefont", "bgsound", "menuitem", "param", "source", "track",
];
const PRESERVE_WHITESPACE: &[&str] = &["pre", "plaintext", "title", "textarea", "script"];
const DATA_TAGS: &[&str] = &["iframe", "noembed", "noframes", "script", "style", "xmp"];
/// Controls and embedded objects that separate the text around them.
const TEXT_BOUNDARIES: &[&str] = &[
    "button", "input", "select", "textarea", "option", "output", "progress", "meter", "img",
    "picture", "audio", "video", "canvas", "object", "embed", "iframe",
];
const BOOLEAN_ATTRIBUTES: &[&str] = &[
    "allowfullscreen", "async", "autofocus", "checked", "compact", "declare", "default", "defer",
    "disabled", "formnovalidate", "hidden", "inert", "ismap", "itemscope", "multiple", "muted",
    "nohref", "noresize", "noshade", "novalidate", "nowrap", "open", "readonly", "required",
    "reversed", "seamless", "selected", "sortable", "truespeed", "typemustmatch",
];

fn with_name<T>(node: NodeRef, f: impl FnOnce(&str, &str) -> T) -> Option<T> {
    let name = node.qual_name_ref()?;
    Some(f(name.ns.as_ref(), name.local.as_ref()))
}

/// Whether an HTML element (not SVG, MathML or XML) is one of `tags`.
fn html_tag_in(node: NodeRef, tags: &[&str]) -> bool {
    with_name(node, |ns, name| ns == HTML_NS && tags.contains(&name)).unwrap_or(false)
}

fn is_html(node: NodeRef) -> bool {
    with_name(node, |ns, _| ns == HTML_NS).unwrap_or(false)
}

/// The lowercase tag name, `#root` for the document.
pub(super) fn normal_name(node: NodeRef) -> String {
    with_name(node, |_, name| name.to_ascii_lowercase()).unwrap_or_else(|| "#root".into())
}

pub(super) fn is_block(node: NodeRef) -> bool {
    with_name(node, |ns, name| match ns {
        HTML_NS => BLOCK_TAGS.contains(&name),
        SVG_NS => matches!(name, "svg" | "feMerge" | "feMergeNode"),
        MATHML_NS => name == "math",
        _ => false,
    })
    .unwrap_or_else(|| node.is_document() || node.is_fragment())
}

fn is_known(node: NodeRef) -> bool {
    with_name(node, |ns, name| match ns {
        HTML_NS => BLOCK_TAGS.contains(&name) || INLINE_TAGS.contains(&name),
        SVG_NS => matches!(name, "svg" | "feMerge" | "feMergeNode" | "text" | "script"),
        MATHML_NS => matches!(name, "math" | "mi" | "mo" | "msup" | "mn" | "mtext"),
        _ => false,
    })
    .unwrap_or(true)
}

fn is_br(node: NodeRef) -> bool {
    with_name(node, |_, name| name.eq_ignore_ascii_case("br")).unwrap_or(false)
}

/// A text node jsoup keeps as a `DataNode`: script and style contents.
pub(super) fn is_data_text(node: NodeRef) -> bool {
    node.is_text()
        && node.parent().is_some_and(|parent| {
            html_tag_in(parent, DATA_TAGS)
                || with_name(parent, |ns, name| ns == SVG_NS && name == "script").unwrap_or(false)
        })
}

fn is_plain_text(node: NodeRef) -> bool {
    node.is_text() && !is_data_text(node)
}

pub(super) fn comment_text(node: NodeRef) -> String {
    node.query(|n| match &n.data {
        NodeData::Comment { contents } => contents.to_string(),
        _ => String::new(),
    })
    .unwrap_or_default()
}

fn is_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{c}' | '\r')
}

pub(super) fn is_blank(text: &str) -> bool {
    text.chars().all(is_whitespace)
}

/// Java's `String.trim`; unlike `str::trim` it keeps an ideographic space.
pub(super) fn java_trim(text: &str) -> &str {
    text.trim_matches(|c| c <= ' ')
}

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

/// Collapses whitespace, including non-breaking spaces.
pub(super) fn append_normalised(text: &str, out: &mut String, strip_leading: bool) {
    let mut last_was_white = strip_leading;
    for c in text.chars() {
        if is_whitespace(c) || c == '\u{a0}' {
            if !last_was_white {
                out.push(' ');
                last_was_white = true;
            }
        } else if c != '\u{200b}' && c != '\u{ad}' {
            out.push(c);
            last_was_white = false;
        }
    }
}

fn append_text(node: NodeRef, out: &mut String) {
    let text = node.text();
    // jsoup looks at the parent and five levels up.
    let preserved = node
        .ancestors_it(Some(6))
        .any(|ancestor| html_tag_in(ancestor, PRESERVE_WHITESPACE));
    if preserved {
        out.push_str(&text);
    } else {
        let strip = out.ends_with(' ');
        append_normalised(&text, out, strip);
    }
}

fn append_space(out: &mut String) {
    if !out.is_empty() && !out.ends_with(' ') {
        out.push(' ');
    }
}

/// jsoup `Element.text()`.
pub(super) fn soup_text(node: NodeRef) -> String {
    fn has_text(node: NodeRef) -> bool {
        node.descendants_it()
            .any(|n| is_plain_text(n) && !is_blank(&n.text()))
    }
    fn collect(node: NodeRef, out: &mut String) {
        if node.is_text() {
            if !is_data_text(node) {
                append_text(node, out);
            }
            return;
        }
        if !select::is_elementish(node) {
            return;
        }
        let block = is_block(node);
        let boundary = html_tag_in(node, TEXT_BOUNDARIES);
        if block || is_br(node) || boundary && has_text(node) {
            append_space(out);
        }
        for child in node.children_it(false) {
            collect(child, out);
        }
        let before_inline = node
            .next_sibling()
            .is_some_and(|next| is_plain_text(next) || next.is_element() && !is_block(next));
        if before_inline
            && !out.ends_with(' ')
            && (block || boundary || node.element_children().into_iter().any(is_block))
        {
            out.push(' ');
        }
    }
    let mut out = String::new();
    collect(node, &mut out);
    java_trim(&out).to_string()
}

/// jsoup `Element.ownText()`: normalized text of the direct text nodes.
pub(super) fn soup_own_text(node: NodeRef) -> String {
    let mut out = String::new();
    for child in node.children_it(false) {
        if is_plain_text(child) {
            append_text(child, &mut out);
        } else if is_br(child) {
            append_space(&mut out);
        }
    }
    java_trim(&out).to_string()
}

fn append_whole(node: NodeRef, out: &mut String) {
    if is_plain_text(node) {
        out.push_str(&node.text());
    } else if is_br(node) {
        out.push('\n');
    }
}

/// jsoup `Element.wholeText()`: the text as written.
pub(super) fn whole_text_of(node: NodeRef) -> String {
    let mut out = String::new();
    append_whole(node, &mut out);
    node.descendants_it().for_each(|n| append_whole(n, &mut out));
    out
}

pub(super) fn whole_own_text(node: NodeRef) -> String {
    let mut out = String::new();
    node.children_it(false).for_each(|n| append_whole(n, &mut out));
    out
}

// ---------------------------------------------------------------------------
// Printing
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct TextOptions {
    attribute: bool,
    normalise: bool,
    trim_leading: bool,
    trim_trailing: bool,
}

fn escape(text: &str, xml: bool, options: TextOptions, out: &mut String) {
    let (mut last_was_white, mut reached_text, mut skipped) = (false, false, false);
    for c in text.chars() {
        if options.normalise {
            if is_whitespace(c) {
                if options.trim_leading && !reached_text || last_was_white {
                    continue;
                }
                if options.trim_trailing {
                    skipped = true;
                    continue;
                }
                out.push(' ');
                last_was_white = true;
                continue;
            }
            last_was_white = false;
            reached_text = true;
            if std::mem::take(&mut skipped) {
                out.push(' ');
            }
        }
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if options.attribute => out.push_str("&quot;"),
            '\u{a0}' if xml => out.push_str("&#xa0;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c < ' ' && xml => {}
            c if c < ' ' => out.push_str(&format!("&#x{:x};", c as u32)),
            c => out.push(c),
        }
    }
}

/// ` key="value"`, or only the key for a boolean attribute without a value.
pub(super) fn print_attribute(key: &str, value: &str, xml: bool, out: &mut String) {
    out.push(' ');
    out.push_str(key);
    let lower = key.to_ascii_lowercase();
    let collapses = !xml
        && (value.is_empty() || value.eq_ignore_ascii_case(key))
        && BOOLEAN_ATTRIBUTES.contains(&lower.as_str());
    if !collapses {
        out.push_str("=\"");
        let options = TextOptions {
            attribute: true,
            ..Default::default()
        };
        escape(value, xml, options, out);
        out.push('"');
    }
}

fn is_blank_text(node: NodeRef) -> bool {
    is_plain_text(node) && is_blank(&node.text())
}

fn previous_non_blank(node: NodeRef) -> Option<NodeRef> {
    let mut previous = node.prev_sibling();
    while let Some(p) = previous.filter(|p| is_blank_text(*p)) {
        previous = p.prev_sibling();
    }
    previous
}

fn next_non_blank(mut node: Option<NodeRef>) -> Option<NodeRef> {
    while let Some(n) = node.filter(|n| is_blank_text(*n)) {
        node = n.next_sibling();
    }
    node
}

struct Printer {
    root: NodeId,
    xml: bool,
    pretty: bool,
    preserve_whitespace: bool,
    out: String,
}

impl Printer {
    fn new(root: NodeRef, xml: bool, pretty: bool) -> Self {
        let preserves = |n: NodeRef| html_tag_in(n, PRESERVE_WHITESPACE);
        Printer {
            root: root.id,
            xml,
            pretty: pretty && !xml,
            preserve_whitespace: preserves(root) || root.ancestors_it(None).any(preserves),
            out: String::new(),
        }
    }

    fn is_block(node: Option<NodeRef>) -> bool {
        // Looks at the first elements only, like jsoup.
        let has_child_blocks = |node: NodeRef| {
            let mut children = node.children_it(false).filter(|c| c.is_element()).take(5);
            children.any(|child| is_block(child) || !is_known(child))
        };
        node.is_some_and(|node| {
            select::is_elementish(node)
                && (is_br(node)
                    || is_block(node)
                    || !is_known(node)
                        && (node.parent().is_some_and(|p| !p.is_element())
                            || has_child_blocks(node)))
        })
    }

    fn should_indent(&self, node: Option<NodeRef>) -> bool {
        let Some(node) = node.filter(|n| n.id != self.root) else {
            return false;
        };
        if !self.pretty || self.preserve_whitespace || is_blank_text(node) {
            return false;
        }
        if Self::is_block(Some(node)) {
            return true;
        }
        let previous = previous_non_blank(node);
        if Self::is_block(previous) {
            return true;
        }
        let Some(parent) = node.parent() else {
            return false;
        };
        let has_non_text = || parent.children_it(false).take(5).any(|c| !is_plain_text(c));
        if !Self::is_block(Some(parent))
            || html_tag_in(parent, INLINE_CONTAINERS)
            || !has_non_text()
        {
            return false;
        }
        // An inline element goes on; a comment or other node breaks the line.
        previous.is_none_or(|p| !p.is_element() && !is_plain_text(p))
    }

    fn indent(&mut self, depth: usize) {
        self.out.push('\n');
        self.out.extend(std::iter::repeat_n(' ', depth.min(30)));
    }

    fn text(&mut self, node: NodeRef, depth: usize) {
        let text = node.text();
        let mut options = TextOptions::default();
        if self.pretty && !self.preserve_whitespace {
            options.normalise = true;
            if Self::is_block(node.parent()) {
                self.trim(node, &mut options);
                if !is_blank(&text) && self.should_indent(Some(node)) {
                    self.indent(depth);
                }
            }
        }
        escape(&text, self.xml, options, &mut self.out);
    }

    fn trim(&self, node: NodeRef, options: &mut TextOptions) {
        let breaks = |n: NodeRef| !is_plain_text(n) && self.should_indent(Some(n));
        let previous = node.prev_sibling();
        let after_inline = previous.is_some_and(|p| p.is_element() && !Self::is_block(previous));
        options.trim_leading = !after_inline && previous.is_none_or(breaks);

        let next = node.next_sibling();
        options.trim_trailing = next.is_none_or(breaks)
            || next_non_blank(next).is_some_and(|n| {
                is_plain_text(n) && n.text().chars().next().is_some_and(is_whitespace)
            });
    }

    fn node(&mut self, node: NodeRef, depth: usize) {
        if is_plain_text(node) {
            self.text(node, depth);
        } else if node.is_element() {
            self.element(node, depth);
        } else {
            if self.should_indent(Some(node)) {
                self.indent(depth);
            }
            if node.is_text() {
                self.out.push_str(&node.text());
            } else {
                self.leaf(node);
            }
        }
    }

    fn leaf(&mut self, node: NodeRef) {
        let xml = self.xml;
        let text = node.query(|n| match &n.data {
            NodeData::Comment { contents } => format!("<!--{contents}-->"),
            NodeData::ProcessingInstruction { target, contents } => format!("<?{target}{contents}?>"),
            // The XML parser keeps the whole declaration in the name.
            NodeData::Doctype { name, .. } if xml => format!("<!DOCTYPE {name}>"),
            NodeData::Doctype {
                name,
                public_id,
                system_id,
            } => {
                let mut text = String::from("<!doctype");
                if !public_id.is_empty() || !system_id.is_empty() {
                    text = "<!DOCTYPE".into();
                }
                if !name.is_empty() {
                    text += &format!(" {name}");
                }
                if !public_id.is_empty() {
                    text += &format!(" PUBLIC \"{public_id}\"");
                } else if !system_id.is_empty() {
                    text += " SYSTEM";
                }
                if !system_id.is_empty() {
                    text += &format!(" \"{system_id}\"");
                }
                text + ">"
            }
            _ => String::new(),
        });
        self.out.push_str(&text.unwrap_or_default());
    }

    fn element(&mut self, node: NodeRef, depth: usize) {
        if self.should_indent(Some(node)) {
            self.indent(depth);
        }
        let name = element_display_name(node);
        self.out.push('<');
        self.out.push_str(&name);
        for attr in node.attrs() {
            print_attribute(&attr_display_name(&attr), &attr.value, self.xml, &mut self.out);
        }
        let preserves = html_tag_in(node, PRESERVE_WHITESPACE);
        let Some(first) = node.first_child() else {
            let end = match is_html(node) {
                true if html_tag_in(node, VOID_TAGS) => ">".to_string(),
                false if xml::is_self_closed(node) => " />".to_string(),
                _ => format!("></{name}>"),
            };
            self.out.push_str(&end);
            return;
        };
        self.out.push('>');
        let outer = self.preserve_whitespace;
        self.preserve_whitespace |= preserves;
        for child in node.children_it(false) {
            self.node(child, depth + 1);
        }
        if self.should_indent(next_non_blank(Some(first))) {
            self.indent(depth);
        }
        self.preserve_whitespace = outer;
        self.out.push_str(&format!("</{name}>"));
    }
}

fn is_xml(node: NodeRef) -> bool {
    let root = node.tree.root();
    let mut elements = root.children_it(false).filter(|n| n.is_element());
    elements.any(|n| with_name(n, |ns, _| ns == xml::XML_NS).unwrap_or(false))
}

/// jsoup `Element.html()`.
pub(super) fn inner_html(node: NodeRef) -> String {
    let xml = is_xml(node);
    let Some(first) = node.first_child() else {
        return String::new();
    };
    let mut printer = Printer::new(first, xml, true);
    for child in node.children_it(false) {
        printer.node(child, 0);
    }
    match xml {
        true => printer.out,
        false => java_trim(&printer.out).to_string(),
    }
}

/// jsoup `Node.outerHtml()`.
pub(super) fn outer_html(node: NodeRef) -> String {
    if !node.is_element() && select::is_elementish(node) {
        return inner_html(node);
    }
    let mut printer = Printer::new(node, is_xml(node), true);
    printer.node(node, 0);
    printer.out
}

/// The markup of a node as parsed, to be parsed again.
pub(super) fn raw_html(node: NodeRef) -> String {
    let mut printer = Printer::new(node, is_xml(node), false);
    if !node.is_element() && select::is_elementish(node) {
        node.children_it(false).for_each(|n| printer.node(n, 0));
    } else {
        printer.node(node, 0);
    }
    printer.out
}
