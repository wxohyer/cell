//! Borrowed, count-only inputs for a caller's authoring allocation proof.
//!
//! These process-only shapes are not an admission policy or a complete Widget
//! build quote. In particular, Builder attribute overrides, binding sources,
//! slot sources, element/subtree clones, factories, style adapters and token
//! formatting must be paid separately by their owners. No shape is serialized.

use super::{DeclarativeError, StyleSheet, UiElement};
use std::mem::{align_of, size_of};

fn overflow() -> DeclarativeError {
    DeclarativeError::CssQuote("authoring style shape overflow")
}
fn add(a: u64, b: u64) -> Result<u64, DeclarativeError> {
    a.checked_add(b).ok_or_else(overflow)
}
fn mul(a: u64, b: u64) -> Result<u64, DeclarativeError> {
    a.checked_mul(b).ok_or_else(overflow)
}
fn count(value: usize) -> Result<u64, DeclarativeError> {
    value.try_into().map_err(|_| overflow())
}

/// Raw declaration/map extent. Bytes count owned UTF-8 lengths, not capacities.
/// Multiple maps add their separate native node bounds; duplicate declarations
/// in an unparsed source deliberately remain an upper bound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StyleDeclarationShape {
    pub entries: u64,
    pub key_bytes: u64,
    pub value_bytes: u64,
    pub maps: u64,
    pub btree_nodes_upper: u64,
    pub(crate) fields: crate::declarative::AuthoringFieldSources,
}
impl StyleDeclarationShape {
    fn entry(&mut self, key: CssSpan<'_>, value: CssSpan<'_>) -> Result<(), DeclarativeError> {
        // Normalize the small set of ASCII parser field names without an
        // allocation. Longer/non-ASCII keys still contribute their full size.
        let mut key_buf = [0u8; 32];
        let mut used = 0;
        for (_, ch) in key.chars() {
            if !ch.is_ascii() || used == key_buf.len() {
                used = 0;
                break;
            }
            key_buf[used] = ch.to_ascii_lowercase() as u8;
            used += 1;
        }
        let field = std::str::from_utf8(&key_buf[..used]).expect("ASCII field prefix");
        let precision = if field == "format" {
            let raw = &value.source[value.start..value.end];
            if value.comments && raw.contains("/*") {
                u16::MAX as u64
            } else {
                crate::widgets::label_format_precision(raw)
                    .unwrap_or(0)
                    .min(u16::MAX as usize) as u64
            }
        } else {
            0
        };
        self.fields
            .add_value(
                field,
                count(value.len())?,
                value.starts_with("token("),
                precision,
            )
            .ok_or_else(overflow)?;
        self.entries = add(self.entries, 1)?;
        self.key_bytes = add(self.key_bytes, count(key.len())?)?;
        self.value_bytes = add(self.value_bytes, count(value.len())?)?;
        Ok(())
    }
    fn close_map(&mut self) {
        self.maps = 1;
        self.btree_nodes_upper = map_nodes(self.entries);
    }
    fn checked_add(self, other: Self) -> Result<Self, DeclarativeError> {
        Ok(Self {
            entries: add(self.entries, other.entries)?,
            key_bytes: add(self.key_bytes, other.key_bytes)?,
            value_bytes: add(self.value_bytes, other.value_bytes)?,
            maps: add(self.maps, other.maps)?,
            fields: self.fields.plus(other.fields).ok_or_else(overflow)?,
            btree_nodes_upper: add(self.btree_nodes_upper, other.btree_nodes_upper)?,
        })
    }
    fn checked_mul(self, times: u64) -> Result<Self, DeclarativeError> {
        Ok(Self {
            entries: mul(self.entries, times)?,
            key_bytes: mul(self.key_bytes, times)?,
            value_bytes: mul(self.value_bytes, times)?,
            maps: mul(self.maps, times)?,
            fields: self.fields.times(times).ok_or_else(overflow)?,
            btree_nodes_upper: mul(self.btree_nodes_upper, times)?,
        })
    }
    /// Cumulative allocation bound for cloning these declaration maps only.
    /// Includes native map slots and one exact String clone per key/value, with
    /// four words of allocation margin. It excludes destination cascade maps.
    /// The native model follows the workspace's pinned Rust 1.99 BTree B=6:
    /// eleven KV slots, twelve child edges, at least five KV per non-root node.
    pub fn clone_staged_bytes_upper(self) -> Result<u64, DeclarativeError> {
        let native = mul(self.btree_nodes_upper, native_map_node::<String, String>()?)?;
        let text = add(self.key_bytes, self.value_bytes)?;
        add(
            native,
            add(text, mul(self.entries, 8 * size_of::<usize>() as u64)?)?,
        )
    }
    /// Raw merged-map extent with no assumption that declaration keys differ.
    /// A caller pricing insertion churn must account for its insertion kernel;
    /// this field describes one possible final map, not cumulative insert cost.
    fn as_one_map(mut self) -> Self {
        self.close_map();
        self
    }
}

fn map_nodes(entries: u64) -> u64 {
    if entries == 0 {
        0
    } else {
        1 + (entries - 1) / 5
    }
}
fn native_map_node<K, V>() -> Result<u64, DeclarativeError> {
    let kv = count(size_of::<K>() + size_of::<V>())?;
    let alignment = align_of::<K>()
        .max(align_of::<V>())
        .max(align_of::<usize>());
    // Twelve edges plus parent/length/header and allocator/padding margins.
    add(
        mul(kv, 11)?,
        add(20 * size_of::<usize>() as u64, 8 * alignment as u64)?,
    )
}

/// Preparse upper bound from the same block/selector/declaration grammar.
/// `block_declarations` includes allocations overwritten by duplicate keys;
/// `expanded_declarations` includes a separate map per comma-expanded rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StyleParseShape {
    pub source_bytes: u64,
    pub uncommented_bytes: u64,
    pub blocks: u64,
    pub rules: u64,
    pub selector_atoms: u64,
    pub selector_class_items: u64,
    pub selector_owned_text_bytes: u64,
    pub block_declarations: StyleDeclarationShape,
    pub expanded_declarations: StyleDeclarationShape,
}

/// Actual retained parsed-rule extent. Selectors are borrowed during resolve;
/// their owned text and class slots are parser/retained costs, not per-node ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StyleSheetShape {
    pub rules: u64,
    pub rule_size_bytes: u64,
    pub selector_atoms: u64,
    pub selector_class_items: u64,
    pub selector_owned_text_bytes: u64,
    pub declarations: StyleDeclarationShape,
}

/// Selected raw work of the shared matcher, not its complete allocation/work
/// quote. Attribute BTree lookups, declaration traversal/insertion, source
/// parsing and the shape query's own scans must be paid separately by callers.
/// This counter owns no Strings or token vectors.
/// Comparison bytes are a conservative sum of both borrowed operand lengths.
/// Class-scan bytes pay each repeated `split_ascii_whitespace` traversal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StyleMatchWork {
    pub rules_visited: u64,
    pub string_comparisons: u64,
    pub comparison_bytes_upper: u64,
    pub class_scan_bytes_upper: u64,
    pub matched_sort_comparisons_upper: u64,
}
impl StyleMatchWork {
    fn event(&mut self, event: MatchEvent) -> Result<(), DeclarativeError> {
        match event {
            MatchEvent::Compare(a, b) => {
                self.string_comparisons = add(self.string_comparisons, 1)?;
                self.comparison_bytes_upper =
                    add(self.comparison_bytes_upper, add(count(a)?, count(b)?)?)?;
            }
            MatchEvent::ClassScan(bytes) => {
                self.class_scan_bytes_upper = add(self.class_scan_bytes_upper, count(bytes)?)?;
            }
        }
        Ok(())
    }
}

/// Resolve-only raw allocation/work inputs. All matching-rule declarations are
/// counted even if later overridden; duplicate keys cannot hide earlier clones.
/// The final cascade/source/property maps have at most `cascade_upper.entries`.
/// Their text, token formatting and native insertion allocations still belong
/// to the caller's complete resolve/build proof; only the declaration-clone
/// primitive has an explicit staged-bytes method above.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StyleResolveShape {
    pub work: StyleMatchWork,
    pub matched_rules: u64,
    pub matched_rule_pointer_bytes: u64,
    pub declaration_clones: StyleDeclarationShape,
    pub inline_declarations: StyleDeclarationShape,
    pub cascade_upper: StyleDeclarationShape,
    pub source_literal_bytes_upper: u64,
    pub source_token_name_bytes_upper: u64,
    pub source_token_count_upper: u64,
}

fn matching_selector_count(
    selectors: CssSpan<'_>,
    tag: &str,
    id: &str,
    classes: &str,
) -> Result<u64, DeclarativeError> {
    let mut count = 0;
    for selector in selectors.split(',') {
        let mut matches = true;
        visit_selector(selector, |part, span| {
            matches &= match part {
                SelectorPart::Tag => span
                    .chars()
                    .map(|(_, ch)| ch.to_ascii_lowercase())
                    .eq(tag.chars().map(|ch| ch.to_ascii_lowercase())),
                SelectorPart::Id => span.equals(id),
                SelectorPart::Class => classes
                    .split_ascii_whitespace()
                    .any(|candidate| span.equals(candidate)),
            };
            Ok(())
        })?;
        if matches {
            count = add(count, 1)?;
        }
    }
    Ok(count)
}

impl StyleSheet {
    /// Whether any parsed rule selects this actual head. Generated region
    /// and Visibility heads pass their own tag and empty id/classes. No AST
    /// or map is built by this lookup.
    pub fn authoring_may_match_fields(&self, tag: &str, id: &str, classes: &str) -> bool {
        self.rules.iter().any(|rule| {
            rule.selector
                .matches_fields_observing(tag, Some(id), classes, |_| {})
        })
    }

    /// Prospective equivalent for a raw stylesheet. Keep validating grammar
    /// after a match: an error in a later rule still rejects the source.
    pub fn authoring_source_may_match_fields(
        source: &str,
        tag: &str,
        id: &str,
        classes: &str,
    ) -> Result<bool, DeclarativeError> {
        let mut matched = false;
        visit_blocks(
            CssSpan::commented(source, true)?,
            |selectors, declarations| {
                visit_declarations(declarations, |_, _| Ok(()))?;
                matched |= matching_selector_count(selectors, tag, id, classes)? != 0;
                Ok(())
            },
        )?;
        Ok(matched)
    }

    /// Count declaration maps that may be cloned for this rendered head.
    /// Comma selectors each emit a rule. Overridden keys still contribute to
    /// the bound, and unmatched blocks are checked for syntax errors.
    pub fn authoring_source_declarations_for_fields(
        source: &str,
        tag: &str,
        id: &str,
        classes: &str,
    ) -> Result<StyleDeclarationShape, DeclarativeError> {
        let mut total = StyleDeclarationShape::default();
        visit_blocks(
            CssSpan::commented(source, true)?,
            |selectors, declarations| {
                let matched = matching_selector_count(selectors, tag, id, classes)?;
                let mut block = StyleDeclarationShape::default();
                visit_declarations(declarations, |key, value| {
                    if matched != 0 {
                        block.entry(key, value)?;
                    }
                    Ok(())
                })?;
                if matched != 0 {
                    block.close_map();
                    total = total.checked_add(block.checked_mul(matched)?)?;
                }
                Ok(())
            },
        )?;
        Ok(total)
    }

    /// Counts a prospective stylesheet without an AST or scratch collection.
    /// Success allocates nothing; diagnostics use the ordinary CSS error path.
    /// Comments, whitespace, comma expansion and errors use the parser's visitors.
    pub fn authoring_parse_shape(source: &str) -> Result<StyleParseShape, DeclarativeError> {
        Self::count_source_shape(source, false)
    }

    /// Same grammar and counters as authoring_parse_shape; syntax and overflow
    /// failures use fixed diagnostics and never copy attacker-controlled text.
    pub fn authoring_quote_parse_shape(source: &str) -> Result<StyleParseShape, DeclarativeError> {
        Self::count_source_shape(source, true)
    }

    fn count_source_shape(source: &str, brief: bool) -> Result<StyleParseShape, DeclarativeError> {
        let source_span = CssSpan::commented(source, brief)?;
        let mut shape = StyleParseShape {
            source_bytes: count(source.len())?,
            uncommented_bytes: count(source_span.len())?,
            ..Default::default()
        };
        visit_blocks(source_span, |selectors, declarations| {
            shape.blocks = add(shape.blocks, 1)?;
            let mut declaration_shape = StyleDeclarationShape::default();
            visit_declarations(declarations, |key, value| {
                declaration_shape.entry(key, value)
            })?;
            declaration_shape.close_map();
            shape.block_declarations = shape.block_declarations.checked_add(declaration_shape)?;
            let mut rules = 0;
            for selector in selectors.split(',') {
                visit_selector(selector, |part, value| {
                    shape.selector_atoms = add(shape.selector_atoms, 1)?;
                    shape.selector_owned_text_bytes =
                        add(shape.selector_owned_text_bytes, count(value.len())?)?;
                    if part == SelectorPart::Class {
                        shape.selector_class_items = add(shape.selector_class_items, 1)?;
                    }
                    Ok(())
                })?;
                rules = add(rules, 1)?;
            }
            shape.rules = add(shape.rules, rules)?;
            shape.expanded_declarations = shape
                .expanded_declarations
                .checked_add(declaration_shape.checked_mul(rules)?)?;
            Ok(())
        })?;
        Ok(shape)
    }

    /// Borrows actual parsed rules and returns only numeric retained extent.
    pub fn authoring_shape(&self) -> Result<StyleSheetShape, DeclarativeError> {
        let mut shape = StyleSheetShape {
            rules: count(self.rules.len())?,
            rule_size_bytes: count(size_of::<super::StyleRule>())?,
            ..Default::default()
        };
        for rule in &self.rules {
            for text in rule
                .selector
                .tag
                .iter()
                .chain(rule.selector.id.iter())
                .chain(&rule.selector.classes)
            {
                shape.selector_atoms = add(shape.selector_atoms, 1)?;
                shape.selector_owned_text_bytes =
                    add(shape.selector_owned_text_bytes, count(text.len())?)?;
            }
            shape.selector_class_items = add(
                shape.selector_class_items,
                count(rule.selector.classes.len())?,
            )?;
            shape.declarations = shape.declarations.checked_add(declaration_shape(rule)?)?;
        }
        Ok(shape)
    }

    /// Runs the same borrowed matching predicate as real cascade resolution.
    /// This does not resolve token values, allocate the cascade or build widgets.
    pub fn authoring_resolve_shape(
        &self,
        element: &UiElement,
    ) -> Result<StyleResolveShape, DeclarativeError> {
        let mut shape = StyleResolveShape::default();
        for rule in &self.rules {
            shape.work.rules_visited = add(shape.work.rules_visited, 1)?;
            let mut work_ok = Ok(());
            let matched = rule.selector.matches_observing(element, |event| {
                if work_ok.is_ok() {
                    work_ok = shape.work.event(event);
                }
            });
            work_ok?;
            if !matched {
                continue;
            }
            shape.matched_rules = add(shape.matched_rules, 1)?;
            shape.declaration_clones = shape
                .declaration_clones
                .checked_add(declaration_shape(rule)?)?;
            for value in rule.declarations.values() {
                shape.source_value(CssSpan::literal(value))?;
            }
        }
        if let Some(inline) = element.attribute("style") {
            visit_declarations(CssSpan::literal(inline), |key, value| {
                shape.inline_declarations.entry(key, value)?;
                shape.source_value(value)
            })?;
            shape.inline_declarations.close_map();
        }
        shape.cascade_upper = shape
            .declaration_clones
            .checked_add(shape.inline_declarations)?
            .as_one_map();
        shape.matched_rule_pointer_bytes =
            mul(shape.matched_rules, size_of::<&super::StyleRule>() as u64)?;
        // A comparison sort on m elements never needs m² comparisons under the
        // pinned std stable sort. This deliberately avoids an unproved constant
        // in a tighter m*log(m) estimate; it is Work only, never heap Stage.
        shape.work.matched_sort_comparisons_upper = mul(shape.matched_rules, shape.matched_rules)?;
        Ok(shape)
    }
}
impl StyleResolveShape {
    fn source_value(&mut self, value: CssSpan<'_>) -> Result<(), DeclarativeError> {
        let value = value.trimmed();
        if value.starts_with("token(") && value.ends_with(')') {
            let name = value.without_prefix(6).without_last().trimmed();
            self.source_token_count_upper = add(self.source_token_count_upper, 1)?;
            self.source_token_name_bytes_upper =
                add(self.source_token_name_bytes_upper, count(name.len())?)?;
        } else {
            self.source_literal_bytes_upper =
                add(self.source_literal_bytes_upper, count(value.len())?)?;
        }
        Ok(())
    }
}
fn declaration_shape(rule: &super::StyleRule) -> Result<StyleDeclarationShape, DeclarativeError> {
    let mut shape = StyleDeclarationShape::default();
    for (key, value) in &rule.declarations {
        shape.entry(CssSpan::literal(key), CssSpan::literal(value))?;
    }
    shape.close_map();
    Ok(shape)
}

pub(super) enum MatchEvent {
    Compare(usize, usize),
    ClassScan(usize),
}

/// A borrowed view after the exact non-nested comment removal used by parse.
/// Keeping source byte positions allows both parser and counter to share all
/// delimiter/trim/selector/declaration visitors without constructing clean text.
#[derive(Clone, Copy)]
pub(super) struct CssSpan<'a> {
    source: &'a str,
    start: usize,
    end: usize,
    comments: bool,
    brief: bool,
}
impl<'a> CssSpan<'a> {
    pub(super) fn literal(source: &'a str) -> Self {
        Self {
            source,
            start: 0,
            end: source.len(),
            comments: false,
            brief: false,
        }
    }
    fn commented(source: &'a str, brief: bool) -> Result<Self, DeclarativeError> {
        let mut rest = source;
        while let Some(start) = rest.find("/*") {
            let after = &rest[start + 2..];
            let Some(end) = after.find("*/") else {
                return Err(if brief {
                    DeclarativeError::CssQuote("unterminated comment")
                } else {
                    DeclarativeError::Css("unterminated comment".into())
                });
            };
            rest = &after[end + 2..];
        }
        Ok(Self {
            comments: true,
            brief,
            ..Self::literal(source)
        })
    }
    fn error(
        self,
        brief_message: &'static str,
        detail: impl FnOnce() -> String,
    ) -> DeclarativeError {
        if self.brief {
            DeclarativeError::CssQuote(brief_message)
        } else {
            DeclarativeError::Css(detail())
        }
    }
    fn chars(self) -> CssChars<'a> {
        CssChars {
            span: self,
            cursor: self.start,
        }
    }
    fn sub(self, start: usize, end: usize) -> Self {
        Self { start, end, ..self }
    }
    fn trimmed(self) -> Self {
        let mut first = None;
        let mut last = self.start;
        for (at, ch) in self.chars() {
            if !ch.is_whitespace() {
                first.get_or_insert(at);
                last = at + ch.len_utf8();
            }
        }
        self.sub(
            first.unwrap_or(self.end),
            if first.is_some() { last } else { self.end },
        )
    }
    fn len(self) -> usize {
        if self.comments {
            self.chars().map(|(_, c)| c.len_utf8()).sum()
        } else {
            self.end - self.start
        }
    }
    fn is_empty(self) -> bool {
        self.chars().next().is_none()
    }
    fn find(self, needle: char) -> Option<(usize, char)> {
        self.chars().find(|(_, c)| *c == needle)
    }
    pub(super) fn split(self, delimiter: char) -> CssSplit<'a> {
        CssSplit {
            remaining: Some(self),
            delimiter,
        }
    }
    fn split_once(self, delimiter: char) -> Option<(Self, Self)> {
        let (at, ch) = self.find(delimiter)?;
        Some((
            self.sub(self.start, at),
            self.sub(at + ch.len_utf8(), self.end),
        ))
    }
    pub(super) fn to_text(self) -> String {
        if !self.comments {
            return self.source[self.start..self.end].to_owned();
        }
        self.chars().map(|(_, c)| c).collect()
    }
    pub(super) fn to_ascii_lowercase_text(self) -> String {
        if !self.comments {
            return self.source[self.start..self.end].to_ascii_lowercase();
        }
        self.chars().map(|(_, c)| c.to_ascii_lowercase()).collect()
    }
    fn equals(self, expected: &str) -> bool {
        self.chars().map(|(_, c)| c).eq(expected.chars())
    }
    fn starts_with(self, expected: &str) -> bool {
        self.chars()
            .map(|(_, c)| c)
            .take(expected.chars().count())
            .eq(expected.chars())
    }
    fn ends_with(self, expected: char) -> bool {
        self.chars().last().is_some_and(|(_, c)| c == expected)
    }
    fn without_prefix(self, characters: usize) -> Self {
        let start = self.chars().nth(characters).map_or(self.end, |(at, _)| at);
        self.sub(start, self.end)
    }
    fn without_last(self) -> Self {
        self.sub(
            self.start,
            self.chars().last().map_or(self.start, |(at, _)| at),
        )
    }
}
struct CssChars<'a> {
    span: CssSpan<'a>,
    cursor: usize,
}
impl Iterator for CssChars<'_> {
    type Item = (usize, char);
    fn next(&mut self) -> Option<Self::Item> {
        while self.cursor < self.span.end {
            if self.span.comments && self.span.source[self.cursor..self.span.end].starts_with("/*")
            {
                let after = self.cursor + 2;
                let end = self.span.source[after..self.span.end]
                    .find("*/")
                    .expect("prechecked CSS comments");
                self.cursor = after + end + 2;
                continue;
            }
            let at = self.cursor;
            let c = self.span.source[at..self.span.end].chars().next()?;
            self.cursor += c.len_utf8();
            return Some((at, c));
        }
        None
    }
}
pub(super) struct CssSplit<'a> {
    remaining: Option<CssSpan<'a>>,
    delimiter: char,
}
impl<'a> Iterator for CssSplit<'a> {
    type Item = CssSpan<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        let rest = self.remaining.take()?;
        if let Some((head, tail)) = rest.split_once(self.delimiter) {
            self.remaining = Some(tail);
            Some(head)
        } else {
            Some(rest)
        }
    }
}

pub(super) fn visit_blocks(
    mut rest: CssSpan<'_>,
    mut visit: impl FnMut(CssSpan<'_>, CssSpan<'_>) -> Result<(), DeclarativeError>,
) -> Result<(), DeclarativeError> {
    // Only test whether a next block exists. Trimming the whole remaining
    // commented view here would repeatedly scan every later block.
    while rest.chars().any(|(_, ch)| !ch.is_whitespace()) {
        let Some((selectors, after_open)) = rest.split_once('{') else {
            return Err(rest.error("missing '{'", || "missing '{'".into()));
        };
        let Some((declarations, tail)) = after_open.split_once('}') else {
            return Err(rest.error("missing '}'", || "missing '}'".into()));
        };
        visit(selectors.trimmed(), declarations)?;
        rest = tail;
    }
    Ok(())
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SelectorPart {
    Tag,
    Id,
    Class,
}
pub(super) fn visit_selector(
    source: CssSpan<'_>,
    mut visit: impl FnMut(SelectorPart, CssSpan<'_>) -> Result<(), DeclarativeError>,
) -> Result<(), DeclarativeError> {
    let source = source.trimmed();
    if source.is_empty() {
        return Err(source.error("empty selector", || "empty selector".into()));
    }
    if source.chars().any(|(_, c)| c.is_whitespace()) {
        return Err(source.error("unsupported descendant selector", || {
            format!(
                "MVP selectors cannot contain descendants: '{}'",
                source.to_text()
            )
        }));
    }
    let mut markers = source
        .chars()
        .filter(|(_, c)| matches!(c, '.' | '#'))
        .peekable();
    let first = markers.peek().map_or(source.end, |(at, _)| *at);
    let tag = source.sub(source.start, first);
    if !tag.is_empty() && !tag.equals("*") {
        visit(SelectorPart::Tag, tag)?;
    }
    let mut has_id = false;
    while let Some((at, marker)) = markers.next() {
        let end = markers.peek().map_or(source.end, |(at, _)| *at);
        let value = source.sub(at + marker.len_utf8(), end);
        if value.is_empty() {
            return Err(source.error("invalid selector", || {
                format!("invalid selector '{}'", source.to_text())
            }));
        }
        let part = if marker == '#' {
            if has_id {
                return Err(source.error("selector contains more than one id", || {
                    format!("selector '{}' contains more than one id", source.to_text())
                }));
            }
            has_id = true;
            SelectorPart::Id
        } else {
            SelectorPart::Class
        };
        visit(part, value)?;
    }
    Ok(())
}
pub(super) fn visit_declarations(
    source: CssSpan<'_>,
    mut visit: impl FnMut(CssSpan<'_>, CssSpan<'_>) -> Result<(), DeclarativeError>,
) -> Result<(), DeclarativeError> {
    for declaration in source.split(';') {
        let declaration = declaration.trimmed();
        if declaration.is_empty() {
            continue;
        }
        let Some((key, value)) = declaration.split_once(':') else {
            return Err(declaration.error("invalid declaration", || {
                format!("invalid declaration '{}'", declaration.to_text())
            }));
        };
        let (key, value) = (key.trimmed(), value.trimmed());
        if key.is_empty() || value.is_empty() {
            return Err(declaration.error("invalid declaration", || {
                format!("invalid declaration '{}'", declaration.to_text())
            }));
        }
        visit(key, value)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "shape_tests.rs"]
mod shape_tests;
