//! jsoup's selector engine (`org.jsoup.select`): `parse` mirrors `QueryParser`,
//! `Query::matches` the evaluators. The `::node` selectors and `:matchText` are
//! not supported and fail to parse.

use super::html::{is_blank, is_data_text, normal_name};
use super::*;
use std::cell::RefCell;
use std::collections::HashMap;

pub(super) enum Eval {
    All,
    /// The element the query started from (a leading combinator).
    Scope,
    Tag(String),
    TagStarts(String),
    TagEnds(String),
    Id(String),
    Class(String),
    HasAttr(String),
    AttrStarting(String),
    AttrEquals(String, String),
    AttrNot(String, String),
    AttrStarts(String, String),
    AttrEnds(String, String),
    AttrContains(String, String),
    AttrMatches(String, fancy_regex::Regex),
    IndexLess(usize),
    IndexGreater(usize),
    IndexEquals(usize),
    Nth {
        step: i32,
        offset: i32,
        last: bool,
        of_type: bool,
    },
    OnlyChild,
    OnlyOfType,
    Empty,
    Root,
    Contains(String),
    ContainsOwn(String),
    ContainsWhole(String),
    ContainsWholeOwn(String),
    ContainsData(String),
    Matches(fancy_regex::Regex),
    MatchesOwn(fancy_regex::Regex),
    MatchesWhole(fancy_regex::Regex),
    MatchesWholeOwn(fancy_regex::Regex),
    Has(Box<Eval>),
    Is(Box<Eval>),
    Not(Box<Eval>),
    Ancestor(Box<Eval>),
    /// `a > b > c`, outermost first.
    ParentRun(Vec<Eval>),
    PreviousSibling(Box<Eval>),
    ImmediatePreviousSibling(Box<Eval>),
    And(Vec<Eval>),
    Or(Vec<Eval>),
}

impl Eval {
    /// Relative cost; `And` tries its cheapest evaluators first.
    fn cost(&self) -> usize {
        match self {
            Eval::Tag(_) | Eval::Root | Eval::Scope => 1,
            Eval::Id(_) | Eval::HasAttr(_) => 2,
            Eval::AttrEquals(..) | Eval::AttrNot(..) => 3,
            Eval::AttrStarts(..) | Eval::AttrEnds(..) => 4,
            Eval::AttrStarting(_) | Eval::AttrContains(..) => 6,
            Eval::AttrMatches(..) | Eval::Class(_) => 8,
            Eval::MatchesOwn(_) | Eval::MatchesWholeOwn(_) => 7,
            Eval::Matches(_) | Eval::MatchesWhole(_) => 8,
            Eval::All | Eval::Contains(_) | Eval::ContainsWhole(_) => 10,
            Eval::Has(e) => 10 * e.cost(),
            Eval::Ancestor(e) => 8 * e.cost(),
            Eval::PreviousSibling(e) => 3 * e.cost(),
            Eval::Is(e) | Eval::Not(e) | Eval::ImmediatePreviousSibling(e) => 2 + e.cost(),
            Eval::ParentRun(list) => 2 + list.iter().map(Eval::cost).sum::<usize>(),
            Eval::And(list) | Eval::Or(list) => list.iter().map(Eval::cost).sum(),
            _ => 5,
        }
    }
}

fn and(left: Option<Eval>, right: Eval) -> Eval {
    match left {
        None => right,
        Some(Eval::And(mut list)) => {
            list.push(right);
            Eval::And(list)
        }
        Some(left) => Eval::And(vec![left, right]),
    }
}

/// Sorts every `And` by cost, once parsing is done.
fn sort(eval: &mut Eval) {
    match eval {
        Eval::And(list) => {
            list.iter_mut().for_each(sort);
            list.sort_by_key(Eval::cost);
        }
        Eval::Or(list) | Eval::ParentRun(list) => list.iter_mut().for_each(sort),
        Eval::Has(e)
        | Eval::Is(e)
        | Eval::Not(e)
        | Eval::Ancestor(e)
        | Eval::PreviousSibling(e)
        | Eval::ImmediatePreviousSibling(e) => sort(e),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{c}' | '\r')
}

fn is_ident(c: char) -> bool {
    c == '-' || c == '_' || c.is_ascii_alphanumeric() || c >= '\u{80}'
}

struct Parser<'q> {
    query: &'q str,
    rest: &'q str,
}

/// Parses a query; the error is the message of the `SelectorParseException`.
pub(super) fn parse(query: &str) -> Result<Eval, String> {
    if query.is_empty() {
        return Err("String must not be empty".into());
    }
    let query = query.trim_matches(|c| c <= ' ');
    let mut parser = Parser { query, rest: query };
    let mut eval = parser.group()?;
    parser.skip_space();
    if !parser.rest.is_empty() {
        return Err(parser.unexpected());
    }
    sort(&mut eval);
    Ok(eval)
}

impl<'q> Parser<'q> {
    fn unexpected(&self) -> String {
        format!(
            "Could not parse query '{}': unexpected token at '{}'",
            self.query, self.rest
        )
    }

    fn peek(&self) -> Option<char> {
        self.rest.chars().next()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.rest = &self.rest[c.len_utf8()..];
        Some(c)
    }

    fn chomp(&mut self, prefix: &str) -> bool {
        match self.rest.strip_prefix(prefix) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn skip_space(&mut self) -> bool {
        let rest = self.rest.trim_start_matches(is_space);
        let seen = rest.len() != self.rest.len();
        self.rest = rest;
        seen
    }

    fn group(&mut self) -> Result<Eval, String> {
        let mut list = vec![self.selector()?];
        while self.chomp(",") {
            list.push(self.selector()?);
        }
        Ok(if list.len() == 1 { list.remove(0) } else { Eval::Or(list) })
    }

    fn selector(&mut self) -> Result<Eval, String> {
        self.skip_space();
        let is_combinator = |c: &char| matches!(c, '>' | '+' | '~');
        let mut left = if self.peek().as_ref().is_some_and(is_combinator) {
            Eval::Scope
        } else {
            self.sequence()?
        };
        loop {
            let descends = self.skip_space();
            let combinator = match self.peek() {
                Some(c) if is_combinator(&c) => {
                    self.next();
                    c
                }
                Some(',' | ')') => break,
                _ if descends => ' ',
                _ => break,
            };
            let right = self.sequence()?;
            left = match combinator {
                '>' => match left {
                    Eval::ParentRun(mut run) => {
                        run.push(right);
                        Eval::ParentRun(run)
                    }
                    left => Eval::ParentRun(vec![left, right]),
                },
                '+' => and(Some(Eval::ImmediatePreviousSibling(Box::new(left))), right),
                '~' => and(Some(Eval::PreviousSibling(Box::new(left))), right),
                _ => and(Some(Eval::Ancestor(Box::new(left))), right),
            };
        }
        Ok(left)
    }

    fn sequence(&mut self) -> Result<Eval, String> {
        self.skip_space();
        let mut left = None;
        if self.peek().is_some_and(char::is_alphanumeric) || self.rest.starts_with("*|") {
            left = Some(self.tag()?);
        } else if self.chomp("*") {
            left = Some(Eval::All);
        }
        while let Some(right) = self.subclass()? {
            left = Some(and(left, right));
        }
        left.ok_or_else(|| self.unexpected())
    }

    fn tag(&mut self) -> Result<Eval, String> {
        let mut name = String::new();
        while let Some(c) = self.peek() {
            if c == '\\' {
                self.next();
                match self.next() {
                    Some(escaped) => name.push(escaped),
                    None => break,
                }
            } else if c.is_alphanumeric() || matches!(c, '*' | '|' | '_' | '-') {
                name.push(c);
                self.next();
            } else {
                break;
            }
        }
        let name = name.to_lowercase();
        Ok(if let Some(local) = name.strip_prefix("*|") {
            Eval::Or(vec![
                Eval::Tag(local.to_string()),
                Eval::TagEnds(format!(":{local}")),
            ])
        } else if let Some(prefix) = name.strip_suffix("|*") {
            Eval::TagStarts(format!("{prefix}:"))
        } else {
            Eval::Tag(name.replace('|', ":"))
        })
    }

    fn identifier(&mut self) -> Result<String, String> {
        if self.rest.is_empty() {
            return Err("CSS identifier expected, but end of input found".into());
        }
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if is_ident(c) {
                out.push(c);
                self.next();
            } else if c == '\\' {
                self.next();
                self.escape(&mut out);
            } else {
                break;
            }
        }
        Ok(out)
    }

    /// What follows a backslash: a character or up to six hex digits.
    fn escape(&mut self, out: &mut String) {
        let digits = self.rest.len()
            - self
                .rest
                .trim_start_matches(|c: char| c.is_ascii_hexdigit())
                .len();
        if digits == 0 {
            out.push(self.next().unwrap_or('\u{fffd}'));
            return;
        }
        let (hex, rest) = self.rest.split_at(digits.min(6));
        self.rest = rest;
        let code = u32::from_str_radix(hex, 16).unwrap_or(0);
        let decoded = char::from_u32(code).filter(|c| *c != '\0');
        out.push(decoded.unwrap_or('\u{fffd}'));
        if !self.chomp("\r\n") && self.peek().is_some_and(is_space) {
            self.next();
        }
    }

    fn subclass(&mut self) -> Result<Option<Eval>, String> {
        let named = |name: String, make: fn(String) -> Eval| match name.is_empty() {
            true => Err("String must not be empty".to_string()),
            false => Ok(Some(make(name))),
        };
        if self.chomp("#") {
            let name = self.identifier()?;
            named(name, Eval::Id)
        } else if self.chomp(".") {
            let name = self.identifier()?;
            named(name, Eval::Class)
        } else if self.rest.starts_with('[') {
            self.attribute().map(Some)
        } else if self.rest.starts_with("::") {
            Err(self.unexpected())
        } else if self.chomp(":") {
            self.pseudo().map(Some)
        } else {
            Ok(None)
        }
    }

    /// The text between a balanced pair, honouring quotes, escapes and the
    /// regex quoting `\Q..\E`. Anything in front of the opener is included.
    fn balanced(&mut self, open: char, close: char) -> Result<String, String> {
        let start = self.rest;
        let mut out = String::new();
        let mut depth = 0;
        let mut previous = '\0';
        let (mut single, mut double, mut literal) = (false, false, false);
        while let Some(c) = self.next() {
            if previous == '\\' {
                match c {
                    'Q' => literal = true,
                    'E' => literal = false,
                    _ => {}
                }
                out.push(c);
            } else {
                match c {
                    '\'' if !double => single = !single,
                    '"' if !single => double = !double,
                    _ => {}
                }
                if single || double || literal {
                    out.push(c);
                } else if c == open {
                    depth += 1;
                    if depth > 1 {
                        out.push(c);
                    }
                } else if c == close {
                    depth -= 1;
                    if depth > 0 {
                        out.push(c);
                    }
                } else {
                    out.push(c);
                }
            }
            previous = c;
            if depth <= 0 {
                break;
            }
        }
        if depth > 0 {
            self.rest = start;
            return Err(format!("Did not find balanced marker at '{out}'"));
        }
        Ok(out)
    }

    fn attribute(&mut self) -> Result<Eval, String> {
        let body = self.balanced('[', ']')?;
        let operators = ["=", "!=", "^=", "$=", "*=", "~="];
        let at = body
            .char_indices()
            .map(|(i, _)| i)
            .find(|i| operators.iter().any(|op| body[*i..].starts_with(op)));
        let (key, rest) = body.split_at(at.unwrap_or(body.len()));
        let key = key.trim().to_lowercase();
        if key.is_empty() {
            return Err("String must not be empty".into());
        }
        if key == "abs:" {
            return Err("Absolute attribute key must have a name".into());
        }
        if rest.is_empty() {
            return Ok(match key.strip_prefix('^') {
                Some(prefix) => Eval::AttrStarting(prefix.to_string()),
                None if key == "*" => Eval::AttrStarting(String::new()),
                None => Eval::HasAttr(key),
            });
        }
        if let Some(pattern) = rest.strip_prefix("~=") {
            return Ok(Eval::AttrMatches(key, regex(pattern)?));
        }
        let (operator, value) = match rest.strip_prefix('=') {
            Some(value) => ("=", value),
            None => rest.split_at(2),
        };
        let quoted = |q: char| value.starts_with(q) && value.ends_with(q);
        let value = match quoted('"') || quoted('\'') {
            true if value.len() < 2 => return Err("Quoted value must have content".into()),
            true => &value[1..value.len() - 1],
            false => value,
        };
        let value = value.to_lowercase();
        Ok(match operator {
            "=" => Eval::AttrEquals(key, value),
            "!=" => Eval::AttrNot(key, value),
            "^=" => Eval::AttrStarts(key, value),
            "$=" => Eval::AttrEnds(key, value),
            _ => Eval::AttrContains(key, value),
        })
    }

    /// The argument of a text or regex pseudo selector.
    fn argument(&mut self, name: &str) -> Result<String, String> {
        let text = self.balanced('(', ')')?;
        match text.is_empty() {
            true => Err(format!(":{name}(text) query must not be empty")),
            false => Ok(text),
        }
    }

    fn index(&mut self) -> Result<usize, String> {
        let text = self.balanced('(', ')')?;
        text.trim()
            .parse()
            .map_err(|_| "Index must be numeric".to_string())
    }

    fn nested(&mut self, name: &str) -> Result<Box<Eval>, String> {
        let error = || format!(":{name}() must have a selector");
        if !self.chomp("(") {
            return Err(error());
        }
        let eval = self.group()?;
        if !self.chomp(")") {
            return Err(error());
        }
        Ok(Box::new(eval))
    }

    fn pseudo(&mut self) -> Result<Eval, String> {
        let nth = |step, offset, last, of_type| Eval::Nth {
            step,
            offset,
            last,
            of_type,
        };
        let name = self.identifier()?;
        Ok(match name.as_str() {
            "lt" => Eval::IndexLess(self.index()?),
            "gt" => Eval::IndexGreater(self.index()?),
            "eq" => Eval::IndexEquals(self.index()?),
            "has" => Eval::Has(self.nested("has")?),
            "is" => Eval::Is(self.nested("is")?),
            "not" => {
                let inner = self.balanced('(', ')')?;
                if inner.is_empty() {
                    return Err(":not(selector) subselect must not be empty".into());
                }
                Eval::Not(Box::new(parse(&inner)?))
            }
            "contains" => Eval::Contains(folded(&unescape(&self.argument(&name)?))),
            "containsOwn" => Eval::ContainsOwn(folded(&unescape(&self.argument(&name)?))),
            "containsWholeText" => Eval::ContainsWhole(unescape(&self.argument(&name)?)),
            "containsWholeOwnText" => Eval::ContainsWholeOwn(unescape(&self.argument(&name)?)),
            "containsData" => {
                Eval::ContainsData(unescape(&self.argument(&name)?).to_lowercase())
            }
            "matches" => Eval::Matches(regex(&self.argument(&name)?)?),
            "matchesOwn" => Eval::MatchesOwn(regex(&self.argument(&name)?)?),
            "matchesWholeText" => Eval::MatchesWhole(regex(&self.argument(&name)?)?),
            "matchesWholeOwnText" => Eval::MatchesWholeOwn(regex(&self.argument(&name)?)?),
            "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
                let (step, offset) = nth_formula(&self.balanced('(', ')')?)?;
                nth(step, offset, name.contains("last"), name.ends_with("type"))
            }
            "first-child" => nth(0, 1, false, false),
            "last-child" => nth(0, 1, true, false),
            "first-of-type" => nth(0, 1, false, true),
            "last-of-type" => nth(0, 1, true, true),
            "only-child" => Eval::OnlyChild,
            "only-of-type" => Eval::OnlyOfType,
            "empty" => Eval::Empty,
            "root" => Eval::Root,
            _ => return Err(self.unexpected()),
        })
    }
}

fn regex(pattern: &str) -> Result<fancy_regex::Regex, String> {
    compile_java_regex(pattern).ok_or_else(|| format!("Pattern syntax error: {pattern}"))
}

/// jsoup's `TokenQueue.unescape`.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = '\0';
    for mut c in text.chars() {
        if c != '\\' {
            out.push(c);
        } else if last == '\\' {
            out.push(c);
            c = '\0';
        }
        last = c;
    }
    out
}

/// Whitespace collapsed and lowercase, as `:contains` compares text.
fn folded(text: &str) -> String {
    let mut out = String::new();
    html::append_normalised(text, &mut out, false);
    out.to_lowercase()
}

/// `odd`, `even`, `3`, `2n+1`, `-n + 3`.
fn nth_formula(text: &str) -> Result<(i32, i32), String> {
    let text = text.trim().to_lowercase();
    let error = || format!("Could not parse nth-index '{text}': unexpected format");
    let number = |s: &str| {
        let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
        match !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            true => s.parse::<i32>().map_err(|_| error()),
            false => Err(error()),
        }
    };
    match text.as_str() {
        "odd" => return Ok((2, 1)),
        "even" => return Ok((2, 0)),
        _ => {}
    }
    let Some((step, offset)) = text.split_once('n') else {
        return Ok((0, number(&text)?));
    };
    let step = match step {
        "" | "+" => 1,
        "-" => -1,
        step => number(step)?,
    };
    let offset: String = offset.chars().filter(|c| !is_space(*c)).collect();
    let offset = if offset.is_empty() { 0 } else { number(&offset)? };
    Ok((step, offset))
}

/// Writes a name so that it parses back as an identifier.
pub(super) fn escape_identifier(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if !is_ident(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

// ---------------------------------------------------------------------------
// Matching
// ---------------------------------------------------------------------------

/// The element parent; `None` for detached elements and the document.
fn parent(node: NodeRef) -> Option<NodeRef> {
    node.parent()
}

/// Runs a query against a document.
pub(super) struct Query<'a> {
    pub doc: &'a JsoupDocRef,
    pub eval: &'a Eval,
    /// Results of the evaluators that look at the same ancestor or sibling for
    /// many elements, by evaluator, root and node.
    memo: RefCell<HashMap<(usize, NodeId, NodeId), bool>>,
}

impl<'a> Query<'a> {
    pub fn new(doc: &'a JsoupDocRef, eval: &'a Eval) -> Self {
        Query {
            doc,
            eval,
            memo: RefCell::default(),
        }
    }

    pub fn matches(&self, root: NodeRef, node: NodeRef) -> bool {
        self.test(self.eval, root, node)
    }

    /// The matches among `root` and its descendants, in document order.
    pub fn select(&'a self, root: NodeRef<'a>) -> impl Iterator<Item = NodeRef<'a>> {
        std::iter::once(root)
            .chain(root.descendants_it())
            .filter(move |node| is_elementish(*node) && self.matches(root, *node))
    }

    fn remembered(&self, eval: &Eval, root: NodeRef, node: NodeRef) -> bool {
        let key = (std::ptr::from_ref(eval) as usize, root.id, node.id);
        if let Some(known) = self.memo.borrow().get(&key) {
            return *known;
        }
        let result = self.test(eval, root, node);
        self.memo.borrow_mut().insert(key, result);
        result
    }

    fn attr(&self, node: NodeRef, key: &str) -> Option<String> {
        node_has_attr_jsoup(self.doc, node, key)
            .then(|| element_attr_resolved(self.doc, node, key).to_lowercase())
    }

    fn test(&self, eval: &Eval, root: NodeRef, node: NodeRef) -> bool {
        let is_root = node.id == root.id;
        let found = |re: &fancy_regex::Regex, text: String| re.is_match(&text).unwrap_or(false);
        match eval {
            Eval::All => true,
            Eval::Scope => is_root,
            Eval::Tag(name) => normal_name(node) == *name,
            Eval::TagStarts(prefix) => normal_name(node).starts_with(prefix.as_str()),
            Eval::TagEnds(suffix) => normal_name(node).ends_with(suffix.as_str()),
            Eval::Id(id) => attr_value_ci(node, "id").unwrap_or_default() == *id,
            Eval::Class(class) => has_class_ci(node, class),
            Eval::HasAttr(key) => node_has_attr_jsoup(self.doc, node, key),
            Eval::AttrStarting(prefix) => node
                .attrs()
                .iter()
                .any(|a| attr_display_name(a).to_lowercase().starts_with(prefix)),
            Eval::AttrEquals(key, value) => self.attr(node, key).is_some_and(|v| v == *value),
            Eval::AttrNot(key, value) => self.attr(node, key).unwrap_or_default() != *value,
            Eval::AttrStarts(key, value) => {
                self.attr(node, key).is_some_and(|v| v.starts_with(value))
            }
            Eval::AttrEnds(key, value) => self.attr(node, key).is_some_and(|v| v.ends_with(value)),
            Eval::AttrContains(key, value) => {
                self.attr(node, key).is_some_and(|v| v.contains(value))
            }
            Eval::AttrMatches(key, re) => {
                node_has_attr_jsoup(self.doc, node, key)
                    && found(re, element_attr_resolved(self.doc, node, key))
            }
            Eval::IndexLess(index) => !is_root && element_sibling_index(node) < *index,
            Eval::IndexGreater(index) => element_sibling_index(node) > *index,
            Eval::IndexEquals(index) => element_sibling_index(node) == *index,
            Eval::Nth {
                step,
                offset,
                last,
                of_type,
            } => {
                if !parent(node).is_some_and(|p| p.is_element()) {
                    return false;
                }
                let name = normal_name(node);
                let mut position = 1;
                let next = |n: NodeRef<'a>| match last {
                    true => n.next_element_sibling(),
                    false => n.prev_element_sibling(),
                };
                let mut sibling = next(NodeRef::new(node.id, &self.doc.doc.tree));
                while let Some(s) = sibling {
                    if !of_type || normal_name(s) == name {
                        position += 1;
                    }
                    sibling = next(s);
                }
                let distance = position - offset;
                match step {
                    0 => distance == 0,
                    step => distance * step >= 0 && distance % step == 0,
                }
            }
            Eval::OnlyChild => {
                parent(node).is_some_and(|p| p.is_element())
                    && node.prev_element_sibling().is_none()
                    && node.next_element_sibling().is_none()
            }
            Eval::OnlyOfType => parent(node).is_some_and(|p| {
                let name = normal_name(node);
                let same = |n: &NodeRef| normal_name(*n) == name;
                p.is_element() && p.element_children().iter().filter(|n| same(n)).count() == 1
            }),
            Eval::Empty => node.children_it(false).all(|child| {
                !child.is_element() && !(child.is_text() && !is_blank(&child.text()))
            }),
            Eval::Root => match root.is_element() {
                true => is_root,
                false => root.first_element_child().is_some_and(|first| first.id == node.id),
            },
            Eval::Contains(text) => soup_text(node).to_lowercase().contains(text),
            Eval::ContainsOwn(text) => soup_own_text(node).to_lowercase().contains(text),
            Eval::ContainsWhole(text) => whole_text_of(node).contains(text),
            Eval::ContainsWholeOwn(text) => whole_own_text(node).contains(text),
            Eval::ContainsData(text) => data_of(node).to_lowercase().contains(text),
            Eval::Matches(re) => found(re, soup_text(node)),
            Eval::MatchesOwn(re) => found(re, soup_own_text(node)),
            Eval::MatchesWhole(re) => found(re, whole_text_of(node)),
            Eval::MatchesWholeOwn(re) => found(re, whole_own_text(node)),
            Eval::Has(inner) => {
                let sideways = match &**inner {
                    Eval::And(list) | Eval::Or(list) => list.iter().any(|e| {
                        matches!(
                            e,
                            Eval::PreviousSibling(_) | Eval::ImmediatePreviousSibling(_)
                        )
                    }),
                    _ => false,
                };
                if sideways {
                    let siblings = parent(node).map(|p| p.element_children());
                    let mut siblings = siblings.unwrap_or_default().into_iter();
                    if siblings.any(|s| s.id != node.id && self.test(inner, node, s)) {
                        return true;
                    }
                }
                node.descendants_it()
                    .any(|n| n.is_element() && self.test(inner, node, n))
            }
            Eval::Is(inner) => self.test(inner, root, node),
            Eval::Not(inner) => !self.test(inner, root, node),
            Eval::Ancestor(inner) => {
                if is_root {
                    return false;
                }
                let mut ancestor = parent(node);
                while let Some(a) = ancestor {
                    if self.remembered(inner, root, a) {
                        return true;
                    }
                    if a.id == root.id {
                        break;
                    }
                    ancestor = parent(a);
                }
                false
            }
            Eval::ParentRun(run) => {
                if is_root {
                    return false;
                }
                let mut current = Some(node);
                for eval in run.iter().rev() {
                    let Some(n) = current else {
                        return false;
                    };
                    if !self.test(eval, root, n) {
                        return false;
                    }
                    current = parent(n);
                }
                true
            }
            Eval::PreviousSibling(inner) => {
                let mut sibling = node.prev_element_sibling().filter(|_| !is_root);
                while let Some(s) = sibling {
                    if self.remembered(inner, root, s) {
                        return true;
                    }
                    sibling = s.prev_element_sibling();
                }
                false
            }
            Eval::ImmediatePreviousSibling(inner) => {
                let previous = node.prev_element_sibling().filter(|_| !is_root);
                previous.is_some_and(|s| self.remembered(inner, root, s))
            }
            Eval::And(list) => list.iter().all(|e| self.test(e, root, node)),
            Eval::Or(list) => list.iter().any(|e| self.test(e, root, node)),
        }
    }
}

/// jsoup's `Document` is an element too.
pub(super) fn is_elementish(node: NodeRef) -> bool {
    node.is_element() || node.is_document() || node.is_fragment()
}

/// jsoup `Element.data()`: script and style contents, and comments.
pub(super) fn data_of(node: NodeRef) -> String {
    let mut out = String::new();
    for n in node.descendants_it() {
        if is_data_text(n) {
            out.push_str(&n.text());
        } else if n.is_comment() {
            out.push_str(&html::comment_text(n));
        }
    }
    out
}
