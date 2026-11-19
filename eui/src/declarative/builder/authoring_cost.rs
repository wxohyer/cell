//! Pre-admission arithmetic over a borrowed source summary. Work and cumulative
//! staging are independent of unvisited descendants. An unpriced callback or
//! overflow confers no local admission credit.
use super::*;
use crate::declarative::{AuthoringFieldSources, StyleSheetShape};
use std::mem::size_of;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AuthoringInputShape {
    /// Total UTF-8 length of the projected tag, text, attribute keys and values.
    pub text_bytes: u64,
    pub attributes: u64,
    pub inline_style_bytes: u64,
    pub class_bytes: u64,
    pub class_items: u64,
    /// A free-form numeric format may request width unrelated to input length.
    pub formatted: bool,
    /// Exact bounds populated by the normalized UI/attribute visitors. None
    /// is an opaque external upper and conservatively prices all bytes.
    pub fields: Option<AuthoringFieldSources>,
    pub slot_attributes: u64,
    pub slot_bytes: u64,
}

impl AuthoringInputShape {
    pub fn widget(tag: &str, name_bytes: usize, text: &str) -> Option<Self> {
        let mut shape = Self {
            text_bytes: (tag.len() as u64)
                .checked_add(name_bytes as u64)?
                .checked_add(2)?
                .checked_add(text.len() as u64)?,
            attributes: 1,
            fields: Some(Default::default()),
            ..Default::default()
        };
        if !text.is_empty() {
            shape.add_widget_attribute("text", text)?
        }
        Some(shape)
    }
    pub fn add_widget_attribute(&mut self, key: &str, value: &str) -> Option<()> {
        self.text_bytes = self
            .text_bytes
            .checked_add(key.len() as u64)?
            .checked_add(value.len() as u64)?;
        self.attributes = self.attributes.checked_add(1)?;
        match key {
            "class" => {
                self.class_bytes = self.class_bytes.checked_add(value.len() as u64)?;
                self.class_items = self
                    .class_items
                    .checked_add(value.split_ascii_whitespace().count() as u64)?;
            }
            "style" => {
                self.inline_style_bytes = self.inline_style_bytes.checked_add(value.len() as u64)?
            }
            "format" => self.formatted = true,
            _ => {}
        }
        if let Some(source) = &mut self.fields {
            let precision = if key == "format" {
                crate::widgets::label_format_precision(value)
                    .unwrap_or(0)
                    .min(u16::MAX as usize) as u64
            } else {
                0
            };
            source.add_value(
                key,
                value.len() as u64,
                value.trim().starts_with("token("),
                precision,
            )?;
        }
        Some(())
    }
    pub fn add_slot_fields(&mut self, fields: Self) -> Option<()> {
        self.text_bytes = self.text_bytes.checked_add(fields.text_bytes)?;
        self.attributes = self.attributes.checked_add(fields.attributes)?;
        self.slot_bytes = self.slot_bytes.checked_add(fields.text_bytes)?;
        self.slot_attributes = self.slot_attributes.checked_add(fields.attributes)?;
        Some(())
    }
    pub fn add_edit_upper(&mut self, key: &str, value_bytes: u64) -> Option<()> {
        self.text_bytes = self
            .text_bytes
            .checked_add(value_bytes.checked_mul(2)?)?
            .checked_add(key.len() as u64)?;
        self.attributes = self.attributes.checked_add(1)?;
        let field = key.strip_prefix("attribute.").unwrap_or(key);
        if field == "class" {
            self.class_bytes = self.class_bytes.checked_add(value_bytes)?;
            self.class_items = self.class_items.checked_add(value_bytes)?
        }
        if field == "style" {
            self.inline_style_bytes = self.inline_style_bytes.checked_add(value_bytes)?
        }
        self.formatted |= field == "format";
        if let Some(s) = &mut self.fields {
            s.add_value(
                field,
                value_bytes,
                true,
                if field == "format" {
                    u16::MAX as u64
                } else {
                    0
                },
            )?;
        }
        Some(())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AuthoringValidationUpper {
    pub work_units: u64,
    pub staged_bytes: u64,
}

/// Actual parser families attached to the code registration. Opaque parsers
/// receive no bound from native payload size. These are EUI parsing costs;
/// consumers need not know which tag uses any particular implementation.
#[derive(Clone, Copy, Default)]
pub(super) enum ParserAllocation {
    #[default]
    Opaque,
    LayoutFields,
    TextFields,
    NumberFormat,
    #[cfg(feature = "border-beam")]
    Beam,
    #[cfg(feature = "time-picker")]
    Time,
    #[cfg(feature = "color-picker")]
    Palette,
    Marks,
    #[cfg(feature = "math-formula")]
    Formula,
}

impl ParserAllocation {
    fn extra(self, inputs: AuthoringFieldSources, measure: u64) -> Option<u64> {
        let bytes = inputs.values;
        // Unrelated content, font lists, marks and JSON never reach the
        // scalar/vector field parsers. Their own consumers price them below.
        let plain = bytes
            .checked_sub(inputs.content)?
            .checked_sub(inputs.families)?
            .checked_sub(inputs.json)?
            .checked_sub(inputs.colors)?
            .checked_sub(inputs.marks)?
            .checked_sub(inputs.gradient)?;

        // Common field parsing: a numeric vector holds at most one f32 per
        // source byte, capacity growth <4*n (minimum capacity 4); the builder,
        // pure layout and prepared style passes are charged by their caller.
        let vector = plain
            .checked_add(4)?
            .checked_mul(4 * size_of::<f32>() as u64 + 32)?;
        match self {
            Self::Opaque => None,
            Self::LayoutFields => Some(vector),
            Self::TextFields | Self::NumberFormat | Self::Marks => {
                // A family name, icon, prefix, suffix or decoration may own a
                // String. Even splitting each source byte into a new family
                // bounds the Vec slots, String allocation and growing scratch.
                let font_lists = inputs
                    .families
                    .checked_mul(4 * size_of::<crate::FontFamily>() as u64 + 40)?;
                // Constructors and style states may own a label or prefix.
                // Separate field allocation headers from their actual bytes.
                let text = bytes
                    .checked_mul(8)?
                    .checked_add(inputs.entries.checked_mul(8 * 32)?)?
                    .checked_add(font_lists)?;
                let formatting = if matches!(self, Self::NumberFormat) {
                    // f64::MAX, sign, decimal point and default precision.
                    // Explicit formats can use the full u16 precision of
                    // Rust fmt. InputNumber itself clamps to 100 digits.
                    4 * (312 + 32 + inputs.format_precision)
                } else {
                    0
                };
                let mut result = vector
                    .checked_add(text)?
                    .checked_add(formatting)?
                    .checked_add(measure)?;
                if matches!(self, Self::Marks) {
                    // At most 128 value/label pairs, Vec growth, sorted marks,
                    // label truncation and one empty-font measurement per mark.
                    let rows = inputs.marks.min(128);
                    result = result.checked_add(rows.checked_mul(
                        4 * (size_of::<crate::SliderMark>() + size_of::<f32>()) as u64
                            + measure
                            + 64,
                    )?)?;
                }
                Some(result)
            }
            #[cfg(feature = "border-beam")]
            Self::Beam => {
                let stops = inputs
                    .gradient
                    .min(crate::BORDER_BEAM_MAX_GRADIENT_STOPS as u64);
                vector.checked_add(
                    (stops + 4) * (4 * size_of::<crate::BorderBeamGradientStop>() as u64 + 32),
                )
            }
            #[cfg(feature = "time-picker")]
            Self::Time => {
                // Format parsing, the three disabled lists and real TextInput
                // decoration. Each setter can recompute four columns of up
                // to sixty u8 values (plus Vec growth) and align their scroll.
                let columns = 4 * (4 * 60 + 32);
                let refreshes = 2 * (24 + 4);
                vector
                    .checked_add(bytes.checked_mul(4 * (size_of::<String>() as u64 + 32))?)?
                    .checked_add(refreshes * (columns + 4 * measure + 128))
            }
            #[cfg(feature = "color-picker")]
            Self::Palette => {
                // The six numeric ColorFields are inline in their Vec. The
                // hex TextInput and three Select options have separate heap
                // strings. Field sync formats bounded 0..360 channel values.
                let field = size_of::<TextInput>().max(size_of::<InputNumber>())
                    + size_of::<Vec<crate::UiAction>>()
                    + 32;
                let controls = 6 * (field as u64 + 32 * (312 + 32))
                    + 3 * (size_of::<SelectOption>() as u64 + 128);
                // preset-groups parses JSON only up to 16 KiB; syntax errors
                // may first build a nested Value tree. One map per source byte
                // upper-bounds even a separate sparse BTree root per member.
                // Include serde's pinned slow decimal conversion temporary.
                let json = inputs.json.min(16_384);
                let value_slot = size_of::<String>() + size_of::<serde_json::Value>();
                let map = (11 * value_slot + 28 * size_of::<usize>()) as u64;
                let slow_decimal = 2 * (20 + 40 + 80) * 8 + 6 * 32 + 2 * 24;
                let decode = json.checked_mul(map + slow_decimal + 4 * value_slot as u64 + 128)?;
                let presets = inputs.colors.checked_add(json)?.min(256)
                    * (size_of::<math::Rect>() + 4 * size_of::<Color32>() + 64) as u64;
                vector
                    .checked_add(controls)?
                    .checked_add(decode)?
                    .checked_add(presets)?
                    .checked_add(32 * 7 * (measure + 128))
            }
            #[cfg(feature = "math-formula")]
            Self::Formula => {
                // One full validation parse and one constructor parse (+empty
                // root). Each counted node can occupy a Box or a growing row
                // Vec; line rows have two native Node slots. Strings borrow
                // source extent until the parser stores their literal text.
                let limit = crate::formula::FormulaLimits::default();
                let nodes = inputs
                    .content
                    .checked_mul(4)?
                    .checked_add(4)?
                    .min(limit.max_nodes as u64 + 1);
                let unit = 8 * size_of::<crate::formula::Node>() as u64 + 128;
                vector
                    .checked_add(nodes.checked_mul(unit)?.checked_mul(2)?)?
                    .checked_add(bytes.checked_mul(8)?)
            }
        }
    }
}

impl WidgetFactoryRegistry {
    /// One shallow record, raw/pure contracts, full native property, metadata
    /// and style adapter checks and a possible root-edge check. Outgoing
    /// edges, generated Visibility/Dock heads and registry initialization are
    /// charged separately. The caller supplies a bound for the *lowered* head.
    pub fn authoring_node_upper(
        &self,
        tag: &str,
        shape: AuthoringInputShape,
        sheet: StyleSheetShape,
    ) -> Option<AuthoringValidationUpper> {
        self.authoring_node_upper_for_position(tag, shape, sheet, true)
    }

    /// A caller with the actual lowering position can say whether it invokes
    /// validate_authoring_edge(None, ...). Parent-owned edges are billed by
    /// their real caller. Unknown positions retain the possible root edge.
    pub fn authoring_node_upper_for_position(
        &self,
        tag: &str,
        shape: AuthoringInputShape,
        sheet: StyleSheetShape,
        root_edge: bool,
    ) -> Option<AuthoringValidationUpper> {
        let entry = self.factory_cost(tag)?;
        if !self.authoring_contract(tag)?.local {
            return None;
        }
        let layout = self.field_pass(tag, shape, sheet)?;
        let mut raw = shape;
        raw.text_bytes = raw.text_bytes.checked_sub(raw.slot_bytes)?;
        raw.attributes = raw.attributes.checked_sub(raw.slot_attributes)?;
        raw.slot_bytes = 0;
        raw.slot_attributes = 0;
        let mut cost = self.field_pass(tag, raw, sheet)?;
        // validate_record resolves raw attributes once. Its optional style
        // validator clones the resolved map only on its XML-override branch.
        // validate_author_properties' default-style check sees no stylesheet.
        let effective_clone = Self::clones_author_style(tag);
        let default_clone =
            self.descriptor_ref(tag)?.builtin && Self::default_author_style_check(tag);
        let raw_passes = 1 + u64::from(effective_clone) + u64::from(root_edge);
        // resolve_layout and factory_inputs each consume the lowered head,
        // including any incoming Slot fields.
        cost.staged_bytes = cost
            .staged_bytes
            .checked_mul(raw_passes)?
            .checked_add(layout.staged_bytes.checked_mul(2)?)?;
        cost.work_units = cost
            .work_units
            .checked_mul(raw_passes)?
            .checked_add(layout.work_units.checked_mul(2)?)?;
        if default_clone {
            let empty = self.field_pass(tag, raw, StyleSheetShape::default())?;
            cost.staged_bytes = cost.staged_bytes.checked_add(empty.staged_bytes)?;
            cost.work_units = cost.work_units.checked_add(empty.work_units)?;
        }
        let (font, measure) = crate::author_validation_empty_font_allocation()?;
        let (builder, row) = author_validation_builder_allocation();
        // Empty tables on this one-node builder grow to four buckets. Includes
        // registration metadata, source keys, binds and command indexes.
        let tables = (row + 8 * size_of::<usize>() as u64 + 64).checked_mul(4)?;
        let dynamic = shape
            .text_bytes
            .checked_add(sheet.declarations.value_bytes)?
            .checked_add(
                48u64.checked_mul(sheet.declarations.entries.checked_add(shape.attributes)?)?,
            )?;
        let own = match shape.fields {
            Some(known) => known,
            None => AuthoringFieldSources::unknown(
                raw.text_bytes
                    .checked_add(raw.attributes.checked_mul(48)?)?,
                raw.attributes,
                shape.formatted,
            )?,
        };
        let mut inputs = own.plus(sheet.declarations.fields)?;
        if shape.inline_style_bytes != 0 {
            // Opaque inline style in the generic EUI API; neutral author
            // records disallow this field. A later parser error is still paid.
            inputs = inputs.plus(AuthoringFieldSources::unknown(
                shape.inline_style_bytes.checked_mul(48)?,
                shape.inline_style_bytes / 2,
                true,
            )?)?;
        }
        let parser = if let Some(upper) = entry.leaf {
            // One registered raw author parser (empty style), followed by a
            // parsed factory configuration and construction. No style adapter.
            let raw_bytes = raw
                .text_bytes
                .checked_add(raw.attributes.checked_mul(48)?)?;
            let property = upper(raw_bytes)?;
            let factory = upper(dynamic)?;
            cost.work_units = cost
                .work_units
                .checked_add(property.work_units)?
                .checked_add(factory.work_units)?;
            property.staged_bytes.checked_add(factory.staged_bytes)?
        } else {
            // The constructor and prepared style adapter are separate consumers.
            // Pure decoration fields can also produce an initial style state.
            let effective_passes = 1
                + u64::from(entry.pure_fields || entry.style_adapter)
                + u64::from(
                    effective_clone || (cfg!(feature = "descriptions") && tag == "Descriptions"),
                );
            let mut parsed = entry
                .parser
                .extra(inputs, measure)?
                .checked_mul(effective_passes)?;
            if matches!(
                tag,
                "ContextMenu"
                    | "TextInput"
                    | "TimePicker"
                    | "Switch"
                    | "SegmentedControl"
                    | "Splitter"
                    | "ProgressBar"
                    | "BorderBeam"
                    | "Descriptions"
            ) {
                // The extra property parser uses only the raw author's fields.
                parsed = parsed.checked_add(entry.parser.extra(own, measure)?)?;
            }
            let kind = self.layout_descriptor(tag)?.child_slot;
            if !matches!(kind, SlotParentKind::None | SlotParentKind::Unsupported) {
                // validate_container_fields parses geometry ahead of the factory.
                parsed =
                    parsed.checked_add(ParserAllocation::LayoutFields.extra(inputs, measure)?)?;
            }
            parsed
        };
        let native = parser.checked_add(if entry.pure_fields {
            0
        } else {
            4 * (entry.widget_bytes + 32)
        })?;
        let fixed = font
            .checked_add(builder)?
            .checked_add(tables)?
            .checked_add(native)?
            .checked_add(self.local_setup_bytes(tag)?)?;
        cost.staged_bytes = cost.staged_bytes.checked_add(fixed)?;
        cost.work_units = cost.work_units.checked_add(fixed)?;
        if matches!(entry.parser, ParserAllocation::Marks) {
            let marks = inputs.marks.min(128);
            cost.work_units = cost.work_units.checked_add(marks * marks)?;
        }
        Some(cost)
    }

    /// Cost of one actual child head (or a generated Dock region). No child
    /// Widget is built. The head includes its stored Slot's lowered attributes.
    pub fn authoring_edge_upper(
        &self,
        tag: &str,
        shape: AuthoringInputShape,
        sheet: StyleSheetShape,
    ) -> Option<AuthoringValidationUpper> {
        self.field_pass(tag, shape, sheet)
    }

    fn field_pass(
        &self,
        tag: &str,
        s: AuthoringInputShape,
        sheet: StyleSheetShape,
    ) -> Option<AuthoringValidationUpper> {
        let descriptors = self
            .descriptor_ref(tag)
            .map_or(0, |d| d.style_properties.len() as u64);
        // A declaration needs at least a key, ':' and a value; use a byte
        // bound also covering malformed inline text and its diagnostic.
        let css = sheet
            .declarations
            .entries
            .checked_add(s.inline_style_bytes / 2)?;
        let entries = css.checked_add(s.attributes)?;
        let css_bytes = sheet
            .declarations
            .key_bytes
            .checked_add(sheet.declarations.value_bytes)?;
        let source = css_bytes
            .checked_add(s.text_bytes)?
            .checked_add(s.inline_style_bytes)?;
        let word = size_of::<usize>() as u64;
        // XML attrs, cascade, properties, style sources, layout slot sources
        // and binding-source copy. A distinct B-tree may allocate a root even
        // for one key. Collect/extend on the pinned std can bulk build maps;
        // cloning rules with overlap still allocates each rule map separately.
        let node = (size_of::<String>() + size_of::<StyleSource>()) as u64 * 11 + 28 * word;
        let map_nodes = if entries == 0 {
            0
        } else {
            1 + (entries - 1) / 5
        };
        let maps = map_nodes
            .checked_mul(node)?
            .checked_mul(8)?
            .checked_add(sheet.declarations.clone_staged_bytes_upper().ok()?)?;
        // Vec of matching rules including capacity growth and stable-sort
        // scratch; from_sources and XML overrides own both literal and resolved
        // text. An f32 theme number needs <=48 bytes and a color <=9. Price
        // token formatting, diagnostics with escaped values and scratch growth.
        let rule_vec = sheet.rules.checked_add(4)?.checked_mul(5 * word + 32)?;
        let xml_tokens = s.fields.map_or(s.attributes, |f| f.tokens);
        let tokens = sheet
            .declarations
            .entries
            .checked_add(xml_tokens)?
            .checked_add(s.inline_style_bytes / 2)?;
        let owned = source
            .checked_mul(24)?
            .checked_add(entries.checked_mul(24 * 32)?)?
            .checked_add(tokens.checked_mul(24 * 48)?)?;
        // The Slot parser reads at most five operands per field (insets or
        // an anchor expression). Non-slot string/font parsing is paid by its
        // native constructor. Unknown CSS can add a Slot per declaration.
        let slot_fields = s
            .slot_attributes
            .checked_add(css)?
            .checked_add(if s.fields.is_none() { s.attributes } else { 0 })?;
        let parse_scratch = slot_fields.checked_mul(8 * size_of::<&str>() as u64 + 3 * 32)?;
        let staged = maps
            .checked_add(owned)?
            .checked_add(parse_scratch)?
            .checked_add(rule_vec)?
            .checked_add(8 * (size_of::<UiElement>() as u64 + 32))?;
        // Each matching class may rescan all class text, comparing against
        // every class in the selector. The quote takes the all-rules maximum
        // so a prospective id/class change need not be materialized.
        let matcher = sheet
            .selector_class_items
            .checked_mul(s.class_bytes.checked_add(1)?)?
            .checked_add(
                sheet
                    .selector_owned_text_bytes
                    .checked_mul(s.class_items.checked_add(1)?)?,
            )?
            .checked_add(
                sheet
                    .rules
                    .checked_mul(s.text_bytes.checked_add(sheet.rules)?.checked_add(1)?)?,
            )?;
        // BTree key searches and override membership consult descriptor and
        // effective field names. No heap scratch is charged for those scans.
        let iter = entries
            .checked_add(1)?
            .checked_mul(descriptors + 1)?
            .checked_add(
                entries
                    .checked_add(1)?
                    .checked_mul(u64::from(entries.checked_add(1)?.ilog2()) + 1)?,
            )?;
        let work = staged
            .checked_add(matcher)?
            .checked_add(iter.checked_mul(source.checked_add(1)?)?)?;
        Some(AuthoringValidationUpper {
            work_units: work,
            staged_bytes: staged,
        })
    }
}
