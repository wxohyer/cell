use accesskit::{Action, ActionData, ActionRequest, CustomAction, Node, NodeId, Role, TreeId};
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
use accesskit::{TreeInfo, TreeUpdate};
use eui::{
    CheckedState, SemanticsAction, SemanticsActionKind, SemanticsActionRequest, SemanticsNode,
    SemanticsRole, SemanticsTextRun, WidgetId,
};
use std::collections::HashMap;

pub(super) const ROOT: NodeId = NodeId(0);
pub(super) const CUSTOM_ACTION_DISMISS: i32 = 1;
const MAX_RUN_CHARS: usize = u8::MAX as usize;

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub(super) enum InitialSnapshot {
    Source(ConversionSnapshot),
    Converted(TreeUpdate),
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
#[derive(Default)]
pub(super) struct InitialState {
    pub(super) snapshot: Option<InitialSnapshot>,
    pub(super) mapping: NodeMapping,
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub(super) fn tree_info() -> TreeInfo {
    let mut info = TreeInfo::new(ROOT);
    info.toolkit_name = Some("Cell EUI".into());
    info.toolkit_version = Some(env!("CARGO_PKG_VERSION").into());
    info
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
impl InitialState {
    pub(super) fn tree_for_activation(&mut self) -> Option<TreeUpdate> {
        if let Some(InitialSnapshot::Source(source)) = &self.snapshot {
            let (nodes, focus) =
                self.mapping
                    .convert_optional(source.tree.as_ref(), &source.title, source.scale);
            self.snapshot = Some(InitialSnapshot::Converted(TreeUpdate {
                nodes: nodes.into_iter().collect(),
                tree: Some(tree_info()),
                tree_id: TreeId::ROOT,
                focus,
            }));
        }
        match &self.snapshot {
            Some(InitialSnapshot::Converted(tree)) => Some(tree.clone()),
            _ => None,
        }
    }
}

/// Exactly the inputs of NodeMapping::convert_optional. No paint/lease revision
/// stands in for a complete source tree; one previous snapshot is retained.
pub(super) struct ConversionSnapshot {
    pub(super) tree: Option<SemanticsNode>,
    pub(super) title: String,
    pub(super) scale: f64,
}

#[derive(Default)]
pub(super) struct SemanticConversionCache {
    previous: Option<ConversionSnapshot>,
}

impl SemanticConversionCache {
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    pub(super) fn clear(&mut self) {
        self.previous = None;
    }

    pub(super) fn convert_if_needed(
        &mut self,
        mapping: &mut NodeMapping,
        tree: Option<&SemanticsNode>,
        title: &str,
        scale: f64,
        force: bool,
    ) -> Option<(HashMap<NodeId, Node>, NodeId)> {
        let identical = self.previous.as_ref().is_some_and(|previous| {
            previous.tree.as_ref() == tree
                && previous.title == title
                && previous.scale == scale
                && scale.is_finite()
                && scale > 0.0
        });
        if identical && !force {
            return None;
        }
        let converted = mapping.convert_optional(tree, title, scale);
        self.previous = Some(ConversionSnapshot {
            tree: tree.cloned(),
            title: title.to_owned(),
            scale,
        });
        Some(converted)
    }
}

#[derive(Default)]
pub(super) struct NodeMapping {
    pub(super) ids: HashMap<WidgetId, NodeId>,
    pub(super) reverse: HashMap<NodeId, WidgetId>,
    /// Per-`TextRun` mapping from native run ID to `(owner TextInput WidgetId, UTF-8 byte offsets)`.
    pub(super) text_runs: HashMap<NodeId, (WidgetId, Vec<usize>)>,
    next: u64,
}

impl NodeMapping {
    pub(super) fn id(&mut self, widget: WidgetId) -> NodeId {
        *self.ids.entry(widget).or_insert_with(|| {
            self.next = self
                .next
                .checked_add(1)
                .expect("AX node identity space exhausted");
            let id = NodeId(self.next);
            self.reverse.insert(id, widget);
            id
        })
    }

    #[cfg(test)]
    pub(super) fn convert(
        &mut self,
        tree: &SemanticsNode,
        title: &str,
        scale: f64,
    ) -> (HashMap<NodeId, Node>, NodeId) {
        self.convert_optional(Some(tree), title, scale)
    }

    pub(super) fn convert_optional(
        &mut self,
        tree: Option<&SemanticsNode>,
        title: &str,
        scale: f64,
    ) -> (HashMap<NodeId, Node>, NodeId) {
        self.text_runs.clear();
        let mut nodes = HashMap::new();
        let mut focus = ROOT;
        let children = tree
            .map(|tree| self.node(tree, &mut nodes, &mut focus))
            .into_iter()
            .collect::<Vec<_>>();
        let mut root = Node::new(Role::Window);
        root.set_label(title);
        root.set_transform(accesskit::Affine::scale(scale));
        root.set_children(children);
        nodes.insert(ROOT, root);
        // Keep all nodes in the complete semantic tree, including scrollable offscreen nodes.
        // Removed widgets must release their mappings and reject late native actions. Platform
        // IDs remain monotonic so a stale action can never address a different new widget.
        self.ids.retain(|_, id| nodes.contains_key(id));
        self.reverse.retain(|id, _| nodes.contains_key(id));
        // A large temporary document should not permanently retain its peak hash table capacity.
        if self.ids.capacity() > 256 && self.ids.len() < self.ids.capacity() / 4 {
            self.ids.shrink_to(self.ids.len().saturating_mul(2));
        }
        if self.reverse.capacity() > 256 && self.reverse.len() < self.reverse.capacity() / 4 {
            self.reverse.shrink_to(self.reverse.len().saturating_mul(2));
        }
        (nodes, focus)
    }

    fn node(
        &mut self,
        source: &SemanticsNode,
        nodes: &mut HashMap<NodeId, Node>,
        focus: &mut NodeId,
    ) -> NodeId {
        let id = self.id(source.id);
        let mut node = Node::new(
            if source.semantics.sensitive && source.semantics.role == SemanticsRole::TextInput {
                Role::PasswordInput
            } else {
                role(source.semantics.role)
            },
        );
        if let Some(label) = &source.semantics.label {
            node.set_label(label.clone());
        }
        if let Some(description) = &source.semantics.description {
            node.set_description(description.clone());
        }
        if !source.semantics.sensitive
            && let Some(value) = &source.semantics.value
        {
            node.set_value(value.clone());
        }
        if !source.enabled {
            node.set_disabled();
        }
        if source.clips_children {
            node.set_clips_children();
        }
        if source.semantics.read_only {
            node.set_read_only();
        }
        if source.semantics.required {
            node.set_required();
        }
        if source.semantics.invalid {
            node.set_invalid(accesskit::Invalid::True);
        }
        if let Some(error_message) = &source.semantics.error_message
            && !error_message.is_empty()
            && source.semantics.description.is_none()
        {
            node.set_description(error_message.clone());
        }
        if source.semantics.busy {
            node.set_busy();
        }
        if let Some(min) = source.semantics.value_min
            && min.is_finite()
        {
            node.set_min_numeric_value(min);
        }
        if let Some(max) = source.semantics.value_max
            && max.is_finite()
        {
            node.set_max_numeric_value(max);
        }
        if let Some(step) = source.semantics.value_step
            && step.is_finite()
            && step > 0.0
        {
            node.set_numeric_value_step(step);
        }
        if let Some(value) = source.semantics.expanded {
            node.set_expanded(value);
        }
        if let Some(value) = source.semantics.selected {
            node.set_selected(value);
        }
        if let Some(value) = source.semantics.checked {
            node.set_toggled(match value {
                CheckedState::False => accesskit::Toggled::False,
                CheckedState::True => accesskit::Toggled::True,
                CheckedState::Mixed => accesskit::Toggled::Mixed,
            });
        }
        node.set_bounds(bounds(source.bounds));
        let mut has_dismiss = false;
        for action in &source.semantics.actions {
            if source.semantics.sensitive && *action == SemanticsActionKind::SetTextSelection {
                continue;
            }
            if source.enabled {
                if *action == SemanticsActionKind::Dismiss {
                    has_dismiss = true;
                }
                if let Some(action) = platform_action(*action) {
                    node.add_action(action);
                }
            }
        }
        if has_dismiss {
            node.push_custom_action(CustomAction {
                id: CUSTOM_ACTION_DISMISS,
                description: "Dismiss".into(),
            });
        }
        let mut children = source
            .children
            .iter()
            .map(|child| self.node(child, nodes, focus))
            .collect::<Vec<_>>();
        if source.semantics.role == SemanticsRole::TextInput
            && !source.semantics.sensitive
            && let Some(text) = &source.semantics.value
        {
            let run_entries = self.build_text_runs(source, text, nodes);
            if let Some((anchor, caret)) = source.semantics.text_selection
                && let (Some(anchor_pos), Some(focus_pos)) = (
                    locate_text_position(&run_entries, anchor),
                    locate_text_position(&run_entries, caret),
                )
            {
                node.set_text_selection(accesskit::TextSelection {
                    anchor: anchor_pos,
                    focus: focus_pos,
                });
            }
            for (run_id, offsets) in run_entries {
                self.text_runs.insert(run_id, (source.id, offsets));
                children.push(run_id);
            }
        }
        node.set_children(children);
        if source.focused {
            *focus = id;
        }
        nodes.insert(id, node);
        id
    }

    fn build_text_runs(
        &mut self,
        source: &SemanticsNode,
        text: &str,
        nodes: &mut HashMap<NodeId, Node>,
    ) -> Vec<(NodeId, Vec<usize>)> {
        let valid_runs = !source.semantics.text_runs.is_empty()
            && source
                .semantics
                .text_runs
                .iter()
                .all(|run| is_valid_text_run(text, run));
        let mut entries = Vec::new();
        let mut run_index = 0usize;

        if valid_runs {
            for semantic_run in &source.semantics.text_runs {
                let (start, end) = semantic_run.byte_range;
                let slice = &text[start..end];
                let chars: Vec<(usize, char)> = slice.char_indices().collect();
                let line_bounds = math::Rect::from_min_max(
                    source.bounds.min + semantic_run.bounds.min,
                    source.bounds.min + semantic_run.bounds.max,
                );
                if chars.is_empty() {
                    let run_id = self.text_run_id(source.id, run_index);
                    run_index += 1;
                    let mut run = Node::new(Role::TextRun);
                    run.set_value("");
                    run.set_bounds(bounds(line_bounds));
                    run.set_character_lengths(Vec::new());
                    run.set_character_positions(Vec::new());
                    run.set_character_widths(Vec::new());
                    run.set_text_direction(accesskit::TextDirection::LeftToRight);
                    nodes.insert(run_id, run);
                    entries.push((run_id, vec![start]));
                    continue;
                }
                for chunk_start in (0..chars.len()).step_by(MAX_RUN_CHARS) {
                    let chunk_end = (chunk_start + MAX_RUN_CHARS).min(chars.len());
                    let byte_start = start + chars[chunk_start].0;
                    let byte_end = if chunk_end < chars.len() {
                        start + chars[chunk_end].0
                    } else {
                        end
                    };
                    let chunk_slice = &text[byte_start..byte_end];
                    let raw_positions = &semantic_run.character_positions[chunk_start..chunk_end];
                    let raw_widths = &semantic_run.character_widths[chunk_start..chunk_end];
                    let chunk_x_origin = raw_positions.first().copied().unwrap_or(0.0);
                    let chunk_positions: Vec<f32> = raw_positions
                        .iter()
                        .map(|pos| (*pos - chunk_x_origin).max(0.0))
                        .collect();
                    let chunk_widths = raw_widths.to_vec();
                    let chunk_span = chunk_positions
                        .last()
                        .copied()
                        .unwrap_or(0.0)
                        + chunk_widths.last().copied().unwrap_or(0.0);
                    let chunk_bounds = math::Rect::from_min_max(
                        math::Vec2::new(line_bounds.min.x + chunk_x_origin, line_bounds.min.y),
                        math::Vec2::new(
                            line_bounds.min.x + chunk_x_origin + chunk_span.max(0.0),
                            line_bounds.max.y,
                        ),
                    );
                    let run_id = self.text_run_id(source.id, run_index);
                    run_index += 1;
                    let (run, offsets) = make_text_run_node(
                        chunk_slice,
                        byte_start,
                        chunk_bounds,
                        chunk_positions,
                        chunk_widths,
                    );
                    nodes.insert(run_id, run);
                    entries.push((run_id, offsets));
                }
            }
            return entries;
        }

        // Fallback when TextGeometry runs are absent (e.g. unlaid-out widgets or synthetic nodes).
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        if chars.is_empty() {
            let run_id = self.text_run_id(source.id, 0);
            let mut run = Node::new(Role::TextRun);
            run.set_value("");
            run.set_bounds(bounds(source.bounds));
            run.set_character_lengths(Vec::new());
            run.set_character_positions(Vec::new());
            run.set_character_widths(Vec::new());
            run.set_text_direction(accesskit::TextDirection::LeftToRight);
            nodes.insert(run_id, run);
            entries.push((run_id, vec![0]));
            return entries;
        }

        let total_chars = chars.len() as f32;
        let total_width = source.bounds.width().max(0.0);
        let char_width = if total_chars > 0.0 {
            total_width / total_chars
        } else {
            0.0
        };
        for chunk_start in (0..chars.len()).step_by(MAX_RUN_CHARS) {
            let chunk_end = (chunk_start + MAX_RUN_CHARS).min(chars.len());
            let byte_start = chars[chunk_start].0;
            let byte_end = if chunk_end < chars.len() {
                chars[chunk_end].0
            } else {
                text.len()
            };
            let chunk_slice = &text[byte_start..byte_end];
            let chunk_len = chunk_end - chunk_start;
            let x_offset = chunk_start as f32 * char_width;
            let chunk_positions: Vec<f32> = (0..chunk_len).map(|i| i as f32 * char_width).collect();
            let chunk_widths = vec![char_width; chunk_len];
            let chunk_bounds = math::Rect::from_min_max(
                math::Vec2::new(source.bounds.min.x + x_offset, source.bounds.min.y),
                math::Vec2::new(
                    source.bounds.min.x + x_offset + chunk_len as f32 * char_width,
                    source.bounds.max.y,
                ),
            );
            let run_id = self.text_run_id(source.id, run_index);
            run_index += 1;
            let (run, offsets) = make_text_run_node(
                chunk_slice,
                byte_start,
                chunk_bounds,
                chunk_positions,
                chunk_widths,
            );
            nodes.insert(run_id, run);
            entries.push((run_id, offsets));
        }
        entries
    }

    fn text_run_id(&mut self, widget: WidgetId, index: usize) -> NodeId {
        if index == 0 {
            self.id(eui::virtual_semantics_id(widget, "eui:text-run"))
        } else {
            self.id(eui::virtual_semantics_id(
                widget,
                &format!("eui:text-run:{index}"),
            ))
        }
    }

    pub(super) fn action(&self, request: ActionRequest) -> Option<SemanticsActionRequest> {
        if request.target_tree != TreeId::ROOT {
            return None;
        }
        let target = *self.reverse.get(&request.target_node)?;
        let action = match request.action {
            Action::Focus => SemanticsAction::Focus,
            Action::Click => SemanticsAction::Activate,
            Action::Expand => SemanticsAction::Expand,
            Action::Collapse => SemanticsAction::Collapse,
            Action::ScrollIntoView => SemanticsAction::ScrollIntoView,
            Action::ShowContextMenu => SemanticsAction::ShowContextMenu,
            Action::CustomAction => match request.data? {
                ActionData::CustomAction(CUSTOM_ACTION_DISMISS) => SemanticsAction::Dismiss,
                _ => return None,
            },
            Action::SetValue => match request.data? {
                ActionData::Value(value) => SemanticsAction::SetValue(value.into()),
                _ => return None,
            },
            Action::SetTextSelection => match request.data? {
                ActionData::SetTextSelection(selection) => {
                    let (anchor_owner, anchor_offsets) =
                        self.text_runs.get(&selection.anchor.node)?;
                    let (focus_owner, focus_offsets) = self.text_runs.get(&selection.focus.node)?;
                    if *anchor_owner != target || *focus_owner != target {
                        return None;
                    }
                    SemanticsAction::SetTextSelection {
                        anchor: *anchor_offsets.get(selection.anchor.character_index)?,
                        focus: *focus_offsets.get(selection.focus.character_index)?,
                    }
                }
                _ => return None,
            },
            _ => return None,
        };
        Some(SemanticsActionRequest { target, action })
    }
}

fn is_valid_text_run(text: &str, run: &SemanticsTextRun) -> bool {
    let (start, end) = run.byte_range;
    if start > end
        || end > text.len()
        || !text.is_char_boundary(start)
        || !text.is_char_boundary(end)
    {
        return false;
    }
    let char_count = text[start..end].chars().count();
    run.character_positions.len() == char_count && run.character_widths.len() == char_count
}

fn make_text_run_node(
    slice: &str,
    base_byte: usize,
    run_bounds: math::Rect,
    positions: Vec<f32>,
    widths: Vec<f32>,
) -> (Node, Vec<usize>) {
    let mut run = Node::new(Role::TextRun);
    run.set_value(slice);
    run.set_bounds(bounds(run_bounds));
    run.set_character_lengths(
        slice
            .chars()
            .map(|ch| ch.len_utf8() as u8)
            .collect::<Vec<_>>(),
    );
    run.set_character_positions(positions);
    run.set_character_widths(widths);
    let words = word_starts(slice);
    if !words.is_empty() {
        run.set_word_starts(words);
    }
    // EUI's text layout engine (`eui_font`) shapes and lays out editing geometry in LTR order.
    run.set_text_direction(accesskit::TextDirection::LeftToRight);
    let offsets = slice
        .char_indices()
        .map(|(index, _)| base_byte + index)
        .chain(std::iter::once(base_byte + slice.len()))
        .collect::<Vec<_>>();
    (run, offsets)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum WordClass {
    Whitespace,
    Word,
    Cjk,
    Punctuation,
}

fn classify_word_char(ch: char) -> WordClass {
    if ch.is_whitespace() {
        WordClass::Whitespace
    } else if is_cjk(ch) {
        WordClass::Cjk
    } else if ch.is_alphanumeric() || ch == '_' {
        WordClass::Word
    } else {
        WordClass::Punctuation
    }
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x3040..=0x30FF
            | 0xAC00..=0xD7AF
    )
}

/// Computes sorted character-index word starts (fitting in `u8`) for a single `TextRun` chunk.
pub(super) fn word_starts(slice: &str) -> Vec<u8> {
    let mut starts = Vec::new();
    let mut prev: Option<WordClass> = None;
    for (index, ch) in slice.chars().enumerate() {
        let Ok(index_u8) = u8::try_from(index) else {
            break;
        };
        let class = classify_word_char(ch);
        let is_start = match (prev, class) {
            (None, _) => true,
            (Some(WordClass::Whitespace), WordClass::Whitespace) => false,
            (Some(WordClass::Whitespace), _) => true,
            (_, WordClass::Whitespace) => false,
            (Some(WordClass::Cjk), WordClass::Cjk) => true,
            (Some(previous), current) => previous != current,
        };
        if is_start {
            starts.push(index_u8);
        }
        prev = Some(class);
    }
    starts
}

fn locate_text_position(
    runs: &[(NodeId, Vec<usize>)],
    byte_offset: usize,
) -> Option<accesskit::TextPosition> {
    for (run_id, offsets) in runs {
        let (Some(&first), Some(&last)) = (offsets.first(), offsets.last()) else {
            continue;
        };
        if byte_offset >= first && byte_offset <= last {
            let character_index = offsets.partition_point(|index| *index < byte_offset);
            return Some(accesskit::TextPosition {
                node: *run_id,
                character_index: character_index.min(offsets.len().saturating_sub(1)),
            });
        }
    }
    // Clamp to the first or last run if the byte offset lies outside exact run spans.
    let (run_id, offsets) = if runs
        .first()
        .and_then(|(_, o)| o.first())
        .is_some_and(|&first| byte_offset < first)
    {
        runs.first()?
    } else {
        runs.last()?
    };
    let character_index = offsets
        .partition_point(|index| *index < byte_offset)
        .min(offsets.len().saturating_sub(1));
    Some(accesskit::TextPosition {
        node: *run_id,
        character_index,
    })
}

pub(super) fn bounds(rect: math::Rect) -> accesskit::Rect {
    accesskit::Rect {
        x0: f64::from(rect.min.x),
        y0: f64::from(rect.min.y),
        x1: f64::from(rect.max.x),
        y1: f64::from(rect.max.y),
    }
}

pub(super) fn platform_action(action: SemanticsActionKind) -> Option<Action> {
    Some(match action {
        SemanticsActionKind::Focus => Action::Focus,
        SemanticsActionKind::Activate => Action::Click,
        SemanticsActionKind::SetValue => Action::SetValue,
        SemanticsActionKind::SetTextSelection => Action::SetTextSelection,
        SemanticsActionKind::Expand => Action::Expand,
        SemanticsActionKind::Collapse => Action::Collapse,
        SemanticsActionKind::ScrollIntoView => Action::ScrollIntoView,
        SemanticsActionKind::ShowContextMenu => Action::ShowContextMenu,
        SemanticsActionKind::Dismiss => Action::CustomAction,
    })
}

pub(super) fn role(role: SemanticsRole) -> Role {
    match role {
        SemanticsRole::Generic => Role::GenericContainer,
        SemanticsRole::Group => Role::Group,
        SemanticsRole::Button => Role::Button,
        SemanticsRole::CheckBox => Role::CheckBox,
        SemanticsRole::RadioButton => Role::RadioButton,
        SemanticsRole::Switch => Role::Switch,
        SemanticsRole::Slider => Role::Slider,
        SemanticsRole::SpinButton => Role::SpinButton,
        SemanticsRole::Text => Role::Label,
        SemanticsRole::TextInput => Role::TextInput,
        SemanticsRole::ComboBox => Role::ComboBox,
        SemanticsRole::List => Role::List,
        SemanticsRole::ListItem => Role::ListItem,
        SemanticsRole::Tree => Role::Tree,
        SemanticsRole::TreeItem => Role::TreeItem,
        SemanticsRole::TabList => Role::TabList,
        SemanticsRole::Tab => Role::Tab,
        SemanticsRole::Menu => Role::Menu,
        SemanticsRole::MenuItem => Role::MenuItem,
        SemanticsRole::Dialog => Role::Dialog,
        SemanticsRole::Alert => Role::Alert,
        SemanticsRole::ProgressIndicator => Role::ProgressIndicator,
        SemanticsRole::Separator => Role::Splitter,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{Widget, WidgetSemantics};
    use math::{Rect, Vec2};

    #[test]
    fn complete_semantics_snapshot_reuses_conversion_only_for_identical_inputs() {
        let mut cache = SemanticConversionCache::default();
        let mut mapping = NodeMapping::default();
        let original = source(WidgetId::new_v4());
        assert!(
            cache
                .convert_if_needed(&mut mapping, Some(&original), "Lesson", 2.0, false)
                .is_some()
        );
        let equal_snapshot = original.clone();
        assert!(
            cache
                .convert_if_needed(&mut mapping, Some(&equal_snapshot), "Lesson", 2.0, false)
                .is_none()
        );
        // Activation/full requests must not be swallowed by equality reuse.
        assert!(
            cache
                .convert_if_needed(&mut mapping, Some(&equal_snapshot), "Lesson", 2.0, true)
                .is_some()
        );
        assert!(
            cache
                .convert_if_needed(&mut mapping, Some(&equal_snapshot), "Lesson", 2.0, false)
                .is_none()
        );
    }

    #[test]
    fn every_semantic_field_and_child_identity_order_invalidates_conversion() {
        let mut original = source(WidgetId::new_v4());
        original.children = vec![source(WidgetId::new_v4()), source(WidgetId::new_v4())];
        let mutations: &[(&str, fn(&mut SemanticsNode))] = &[
            ("id", |tree| tree.id = WidgetId::new_v4()),
            ("owner", |tree| tree.owner = WidgetId::new_v4()),
            ("clip", |tree| tree.clips_children = !tree.clips_children),
            ("bounds", |tree| tree.bounds.max.x += 1.0),
            ("enabled", |tree| tree.enabled = !tree.enabled),
            ("focused", |tree| tree.focused = !tree.focused),
            ("role", |tree| tree.semantics.role = SemanticsRole::Button),
            ("label", |tree| {
                tree.semantics.label = Some("Changed label".into())
            }),
            ("description", |tree| {
                tree.semantics.description = Some("Changed description".into())
            }),
            ("value", |tree| {
                tree.semantics.value = Some("Changed value".into())
            }),
            ("checked", |tree| {
                tree.semantics.checked = Some(CheckedState::Mixed)
            }),
            ("selected", |tree| tree.semantics.selected = Some(true)),
            ("expanded", |tree| tree.semantics.expanded = Some(true)),
            ("sensitive", |tree| {
                tree.semantics.sensitive = !tree.semantics.sensitive
            }),
            ("read_only", |tree| {
                tree.semantics.read_only = !tree.semantics.read_only
            }),
            ("required", |tree| {
                tree.semantics.required = !tree.semantics.required
            }),
            ("invalid", |tree| {
                tree.semantics.invalid = !tree.semantics.invalid
            }),
            ("error_message", |tree| {
                tree.semantics.error_message = Some("Invalid value".into())
            }),
            ("busy", |tree| {
                tree.semantics.busy = !tree.semantics.busy
            }),
            ("value_min", |tree| {
                tree.semantics.value_min = Some(0.0)
            }),
            ("value_max", |tree| {
                tree.semantics.value_max = Some(100.0)
            }),
            ("value_step", |tree| {
                tree.semantics.value_step = Some(1.0)
            }),
            ("actions", |tree| tree.semantics.actions.clear()),
            ("text_selection", |tree| {
                tree.semantics.text_selection = Some((0, 1))
            }),
            ("text_runs", |tree| {
                tree.semantics.text_runs.push(SemanticsTextRun {
                    byte_range: (0, 7),
                    bounds: Rect::from_min_max(Vec2::ZERO, Vec2::new(40.0, 16.0)),
                    character_positions: vec![0.0, 8.0, 22.0],
                    character_widths: vec![8.0, 14.0, 14.0],
                });
            }),
            ("child_value", |tree| {
                tree.children[0].semantics.value = Some("Child changed".into())
            }),
            ("child_order", |tree| tree.children.swap(0, 1)),
            ("child_removed", |tree| {
                tree.children.pop();
            }),
            ("child_added", |tree| {
                tree.children.push(source(WidgetId::new_v4()))
            }),
        ];
        for (name, mutate) in mutations {
            let mut cache = SemanticConversionCache::default();
            let mut mapping = NodeMapping::default();
            cache
                .convert_if_needed(&mut mapping, Some(&original), "Lesson", 2.0, false)
                .unwrap();
            let mut changed = original.clone();
            mutate(&mut changed);
            assert!(
                cache
                    .convert_if_needed(&mut mapping, Some(&changed), "Lesson", 2.0, false)
                    .is_some(),
                "missed {name}"
            );
        }
    }

    #[test]
    fn title_scale_none_and_empty_tree_have_distinct_complete_keys() {
        let mut cache = SemanticConversionCache::default();
        let mut mapping = NodeMapping::default();
        assert!(
            cache
                .convert_if_needed(&mut mapping, None, "Lesson", 2.0, false)
                .is_some()
        );
        assert!(
            cache
                .convert_if_needed(&mut mapping, None, "Lesson", 2.0, false)
                .is_none()
        );
        assert!(
            cache
                .convert_if_needed(&mut mapping, None, "Renamed", 2.0, false)
                .is_some()
        );
        assert!(
            cache
                .convert_if_needed(&mut mapping, None, "Renamed", 1.0, false)
                .is_some()
        );
        let mut empty_group = source(WidgetId::new_v4());
        empty_group.focused = false;
        empty_group.semantics = WidgetSemantics::with_role(SemanticsRole::Group);
        assert!(empty_group.children.is_empty());
        assert!(
            cache
                .convert_if_needed(&mut mapping, Some(&empty_group), "Renamed", 1.0, false)
                .is_some()
        );
        assert!(
            cache
                .convert_if_needed(&mut mapping, Some(&empty_group), "Renamed", 1.0, false)
                .is_none()
        );
        assert!(
            cache
                .convert_if_needed(&mut mapping, None, "Renamed", 1.0, false)
                .is_some()
        );
        assert!(
            cache
                .convert_if_needed(&mut mapping, None, "Renamed", 1.0, true)
                .is_some()
        );
    }

    #[test]
    fn reused_snapshot_preserves_mapping_but_none_transition_retires_late_actions() {
        let mut cache = SemanticConversionCache::default();
        let mut mapping = NodeMapping::default();
        let original = source(WidgetId::new_v4());
        cache
            .convert_if_needed(&mut mapping, Some(&original), "Lesson", 2.0, false)
            .unwrap();
        let old = mapping.ids[&original.id];
        assert!(
            cache
                .convert_if_needed(&mut mapping, Some(&original), "Lesson", 2.0, false)
                .is_none()
        );
        let focus_request = |target| ActionRequest {
            action: Action::Focus,
            target_tree: TreeId::ROOT,
            target_node: target,
            data: None,
        };
        assert!(mapping.action(focus_request(old)).is_some());
        let (nodes, focus) = cache
            .convert_if_needed(&mut mapping, None, "Lesson", 2.0, false)
            .unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(focus, ROOT);
        assert!(mapping.action(focus_request(old)).is_none());
        assert!(
            cache
                .convert_if_needed(&mut mapping, None, "Lesson", 2.0, false)
                .is_none()
        );
        assert!(mapping.action(focus_request(old)).is_none());
        let replacement = source(WidgetId::new_v4());
        cache
            .convert_if_needed(&mut mapping, Some(&replacement), "Lesson", 2.0, false)
            .unwrap();
        assert_ne!(mapping.ids[&replacement.id], old);
        assert!(mapping.action(focus_request(old)).is_none());
    }

    #[test]
    fn removed_nodes_release_mapping_and_reject_stale_actions_without_reusing_ids() {
        let root_id = WidgetId::new_v4();
        let mut root = source(root_id);
        root.semantics = WidgetSemantics::with_role(SemanticsRole::Group);
        let mut mapping = NodeMapping::default();
        let mut removed_ids = Vec::new();
        let mut stable_root = None;
        for _ in 0..128 {
            let child = source(WidgetId::new_v4());
            root.children = vec![child];
            let (nodes, _) = mapping.convert(&root, "Mapping lifetime", 1.0);
            let current_root = mapping.ids[&root_id];
            assert_eq!(*stable_root.get_or_insert(current_root), current_root);
            // One root, one input and its virtual TextRun; the window has a fixed ID.
            assert_eq!(mapping.ids.len(), nodes.len() - 1);
            assert_eq!(mapping.reverse.len(), nodes.len() - 1);
            for &old in &removed_ids {
                assert!(
                    mapping
                        .action(ActionRequest {
                            action: Action::Focus,
                            target_tree: TreeId::ROOT,
                            target_node: old,
                            data: None,
                        })
                        .is_none()
                );
            }
            let id = mapping.ids[&root.children[0].id];
            assert!(!removed_ids.contains(&id));
            removed_ids.push(id);
        }
        root.children = (0..1024).map(|_| source(WidgetId::new_v4())).collect();
        mapping.convert(&root, "Temporary large document", 1.0);
        assert!(mapping.ids.capacity() > 1024);
        root.children.clear();
        let (nodes, _) = mapping.convert(&root, "Mapping lifetime", 1.0);
        assert_eq!(nodes.len(), 2);
        assert_eq!(mapping.ids.len(), 1);
        assert_eq!(mapping.reverse.len(), 1);
        assert!(mapping.ids.capacity() <= 256);
        assert!(mapping.reverse.capacity() <= 256);
        assert!(mapping.text_runs.is_empty());
    }

    #[test]
    fn sensitive_input_uses_native_secure_role_without_value_selection_or_text_runs() {
        let id = WidgetId::new_v4();
        let mut input = source(id);
        input.semantics.sensitive = true;
        let mut mapping = NodeMapping::default();
        let (nodes, focus) = mapping.convert(&input, "Secure", 2.0);
        let node = &nodes[&focus];
        assert_eq!(node.role(), Role::PasswordInput);
        assert!(node.value().is_none());
        assert!(node.text_selection().is_none());
        assert!(node.children().is_empty());
        assert!(mapping.text_runs.is_empty());
        assert!(!node.supports_action(Action::SetTextSelection));
        assert!(node.supports_action(Action::SetValue));
    }

    #[test]
    fn dismiss_action_maps_to_custom_action_and_round_trips() {
        let id = WidgetId::new_v4();
        let dialog = SemanticsNode {
            id,
            owner: id,
            enabled: true,
            focused: true,
            clips_children: false,
            bounds: Rect::from_min_max(Vec2::new(20.0, 30.0), Vec2::new(320.0, 230.0)),
            semantics: WidgetSemantics {
                role: SemanticsRole::Dialog,
                label: Some("Settings".into()),
                actions: vec![SemanticsActionKind::Dismiss],
                ..Default::default()
            },
            children: vec![],
        };
        let mut mapping = NodeMapping::default();
        let (nodes, focus) = mapping.convert(&dialog, "Dialog", 2.0);
        let node = &nodes[&focus];
        assert!(node.supports_action(Action::CustomAction));
        assert_eq!(
            node.custom_actions(),
            &[CustomAction {
                id: CUSTOM_ACTION_DISMISS,
                description: "Dismiss".into(),
            }]
        );
        let request = mapping
            .action(ActionRequest {
                action: Action::CustomAction,
                target_tree: TreeId::ROOT,
                target_node: focus,
                data: Some(ActionData::CustomAction(CUSTOM_ACTION_DISMISS)),
            })
            .expect("dismiss custom action must map back");
        assert_eq!(request.target, id);
        assert_eq!(request.action, SemanticsAction::Dismiss);
        assert!(
            mapping
                .action(ActionRequest {
                    action: Action::CustomAction,
                    target_tree: TreeId::ROOT,
                    target_node: focus,
                    data: Some(ActionData::CustomAction(999)),
                })
                .is_none()
        );
    }

    #[test]
    fn multiline_text_runs_publish_exact_metrics_word_starts_and_cross_line_selection() {
        let id = WidgetId::new_v4();
        let value = "hello world\n中文ab";
        let line1_end = "hello world\n".len();
        let mut input = source(id);
        input.semantics.value = Some(value.into());
        input.semantics.text_selection = Some((6, line1_end + "中".len()));
        input.semantics.text_runs = vec![
            SemanticsTextRun {
                byte_range: (0, line1_end),
                bounds: Rect::from_min_max(Vec2::new(8.0, 4.0), Vec2::new(96.0, 22.0)),
                character_positions: (0..12).map(|i| i as f32 * 8.0).collect(),
                character_widths: vec![8.0, 8.0, 8.0, 8.0, 8.0, 4.0, 8.0, 8.0, 8.0, 8.0, 8.0, 0.0],
            },
            SemanticsTextRun {
                byte_range: (line1_end, value.len()),
                bounds: Rect::from_min_max(Vec2::new(8.0, 24.0), Vec2::new(56.0, 42.0)),
                character_positions: vec![0.0, 14.0, 28.0, 36.0],
                character_widths: vec![14.0, 14.0, 8.0, 8.0],
            },
        ];
        let mut mapping = NodeMapping::default();
        let (nodes, focus) = mapping.convert(&input, "Editor", 2.0);
        let children = nodes[&focus].children();
        assert_eq!(children.len(), 2);
        let run0 = &nodes[&children[0]];
        let run1 = &nodes[&children[1]];
        assert_eq!(run0.value(), Some("hello world\n"));
        assert_eq!(run0.character_positions().unwrap().len(), 12);
        assert_eq!(run0.character_widths().unwrap()[5], 4.0);
        assert_eq!(run0.word_starts(), &[0, 6]);
        assert_eq!(
            run0.bounds(),
            Some(accesskit::Rect::new(18.0, 24.0, 106.0, 42.0))
        );
        assert_eq!(run1.value(), Some("中文ab"));
        assert_eq!(run1.character_positions().unwrap(), &[0.0, 14.0, 28.0, 36.0]);
        assert_eq!(run1.character_widths().unwrap(), &[14.0, 14.0, 8.0, 8.0]);
        assert_eq!(run1.word_starts(), &[0, 1, 2]);
        let selection = *nodes[&focus].text_selection().unwrap();
        assert_eq!(selection.anchor.node, children[0]);
        assert_eq!(selection.anchor.character_index, 6);
        assert_eq!(selection.focus.node, children[1]);
        assert_eq!(selection.focus.character_index, 1);
        let round_trip = mapping
            .action(ActionRequest {
                action: Action::SetTextSelection,
                target_tree: TreeId::ROOT,
                target_node: focus,
                data: Some(ActionData::SetTextSelection(selection)),
            })
            .unwrap();
        assert_eq!(
            round_trip.action,
            SemanticsAction::SetTextSelection {
                anchor: 6,
                focus: line1_end + "中".len(),
            }
        );
    }

    #[test]
    fn virtual_button_keeps_bounds_owner_identity_and_retina_transform() {
        let owner = WidgetId::new_v4();
        let child = eui::virtual_semantics_id(owner, "card");
        let mut root = source(owner);
        root.semantics = WidgetSemantics::with_role(SemanticsRole::Group);
        root.focused = false;
        root.clips_children = true;
        root.children = vec![SemanticsNode {
            id: child,
            owner,
            bounds: Rect::from_min_max(Vec2::new(12., 76.), Vec2::new(128., 116.)),
            enabled: true,
            focused: true,
            clips_children: false,
            semantics: WidgetSemantics {
                role: SemanticsRole::Button,
                label: Some("Palette card".into()),
                actions: vec![
                    SemanticsActionKind::Activate,
                    SemanticsActionKind::ShowContextMenu,
                ],
                ..Default::default()
            },
            children: vec![],
        }];
        let mut mapping = NodeMapping::default();
        let (nodes, focus) = mapping.convert(&root, "Probe", 2.0);
        assert_eq!(
            nodes[&ROOT].transform(),
            Some(&accesskit::Affine::scale(2.0))
        );
        assert_eq!(
            nodes[&focus].bounds(),
            Some(accesskit::Rect::new(12., 76., 128., 116.))
        );
        assert!(nodes[&mapping.id(owner)].clips_children());
        let request = mapping
            .action(ActionRequest {
                action: Action::ShowContextMenu,
                target_tree: TreeId::ROOT,
                target_node: focus,
                data: None,
            })
            .unwrap();
        assert_eq!(request.target, child);
        assert_eq!(request.action, SemanticsAction::ShowContextMenu);
    }

    fn source(id: WidgetId) -> SemanticsNode {
        SemanticsNode {
            id,
            owner: id,
            enabled: true,
            focused: true,
            clips_children: false,
            bounds: Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(110.0, 60.0)),
            semantics: WidgetSemantics {
                role: SemanticsRole::TextInput,
                value: Some("a中文".into()),
                text_selection: Some((1, 7)),
                actions: vec![
                    SemanticsActionKind::Focus,
                    SemanticsActionKind::SetValue,
                    SemanticsActionKind::SetTextSelection,
                ],
                ..Default::default()
            },
            children: vec![],
        }
    }

    #[test]
    fn converts_logical_bounds_retina_transform_focus_and_utf8_selection() {
        let id = eui::TextInput::new().id();
        let mut mapping = NodeMapping::default();
        let (nodes, focus) = mapping.convert(&source(id), "Test", 2.0);
        assert_eq!(focus, mapping.id(id));
        assert_eq!(
            nodes[&ROOT].transform(),
            Some(&accesskit::Affine::scale(2.0))
        );
        assert_eq!(
            nodes[&focus].bounds(),
            Some(accesskit::Rect::new(10.0, 20.0, 110.0, 60.0))
        );
        let run_id = nodes[&focus].children()[0];
        let run = &nodes[&run_id];
        assert_eq!(run.character_positions().unwrap().len(), 3);
        assert_eq!(run.character_widths().unwrap().len(), 3);
        assert_eq!(run.word_starts(), &[0, 1, 2]);
        let selection = *nodes[&focus].text_selection().unwrap();
        assert_eq!(selection.anchor.character_index, 1);
        assert_eq!(selection.focus.character_index, 3);
        let request = mapping
            .action(ActionRequest {
                action: Action::SetTextSelection,
                target_tree: TreeId::ROOT,
                target_node: focus,
                data: Some(ActionData::SetTextSelection(selection)),
            })
            .unwrap();
        assert_eq!(
            request.action,
            SemanticsAction::SetTextSelection {
                anchor: 1,
                focus: 7
            }
        );
        let (same, same_focus) = mapping.convert(&source(id), "Test", 2.0);
        assert_eq!(same_focus, focus);
        assert_eq!(same, nodes);
    }

    #[test]
    fn foreign_text_runs_and_unknown_targets_cannot_redirect_selection() {
        let id = eui::TextInput::new().id();
        let mut mapping = NodeMapping::default();
        let (_, target) = mapping.convert(&source(id), "Test", 1.0);
        let request = ActionRequest {
            action: Action::SetTextSelection,
            target_tree: TreeId::ROOT,
            target_node: target,
            data: Some(ActionData::SetTextSelection(accesskit::TextSelection {
                anchor: accesskit::TextPosition {
                    node: ROOT,
                    character_index: 0,
                },
                focus: accesskit::TextPosition {
                    node: ROOT,
                    character_index: 0,
                },
            })),
        };
        assert!(mapping.action(request).is_none());
        assert!(
            mapping
                .action(ActionRequest {
                    action: Action::Click,
                    target_tree: TreeId::ROOT,
                    target_node: NodeId(99999),
                    data: None
                })
                .is_none()
        );
    }

    #[test]
    fn empty_embedded_surface_retires_real_actions_without_reusing_native_ids() {
        let original = source(WidgetId::new_v4());
        let mut mapping = NodeMapping::default();
        mapping.convert_optional(Some(&original), "Running project", 2.0);
        let old = mapping.id(original.id);
        let (empty, focus) = mapping.convert_optional(None, "Stopped", 2.0);
        assert_eq!(empty.len(), 1);
        assert_eq!(focus, ROOT);
        assert!(
            mapping
                .action(ActionRequest {
                    action: Action::Click,
                    target_tree: TreeId::ROOT,
                    target_node: old,
                    data: None
                })
                .is_none()
        );
        let replacement = source(WidgetId::new_v4());
        mapping.convert_optional(Some(&replacement), "Next project", 2.0);
        assert_ne!(mapping.id(replacement.id), old);
    }
}
