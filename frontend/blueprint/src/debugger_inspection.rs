//! Host 准备的调试展示文字；不持有 VM、作者状态或用户配置。

use eui::{TreeGridRow, TreeGridRowId};

/// 只读值行；名称、类型、标量文字及脱敏由 Host 提供。
/// 约定帧分组为 `parameters`、`locals`、`returns`、`temporaries`。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DebugValueRow {
    /// 同组内按先序传入，顶层变量为 0，字段和数组元素逐层增加。
    pub depth: usize,
    pub group: String,
    pub name: String,
    pub type_name: String,
    /// 来自已授权类型的两套展示色。组头和无类型行没有色标。
    pub type_marker: Option<eui::ThemedMarker>,
    pub value: String,
    pub state: String,
}

/// 索引只指向当前 Host 投影，不是持久身份或 VM 身份；处理意图前由 Host 重验所选身份与租约。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DebugInspectionModel {
    pub causal: Vec<String>,
    pub selected_causal: Option<usize>,
    pub causal_detail: String,
    pub wait_detail: String,
    pub can_select_caller: bool,
    pub frames: Vec<String>,
    pub selected_frame: Option<usize>,
    pub frame_values: Vec<DebugValueRow>,
    pub instance_values: Vec<DebugValueRow>,
    pub pin_choices: Vec<String>,
    /// 与 pin_choices 顺序相同，未提供时指示器留空。
    pub pin_markers: Vec<Option<eui::ThemedMarker>>,
    pub selected_pin: Option<usize>,
    pub watches: Vec<String>,
    pub selected_watch: Option<usize>,
    pub watch_detail: String,
    pub trace: Vec<String>,
    pub selected_trace: Option<usize>,
    pub trace_detail: String,
    pub trace_enabled: bool,
    pub history: Vec<String>,
    pub selected_history: Option<usize>,
    pub fault: String,
    pub can_inspect: bool,
    /// 定位入口互不回退。Host 只对当前现场内有冻结作者位置的目标开放入口。
    pub can_reveal_frame: bool,
    pub can_reveal_trace: bool,
    pub can_reveal_fault: bool,
    pub can_reveal_wait: bool,
    pub can_watch: bool,
    pub can_record: bool,
    pub truncated: bool,
    pub status: String,
}

// 帧和实例各自受限，避免大型实例挤掉所选帧。与 Host 的快照展示上限一致。
const VALUE_ROWS: usize = 128;

pub(crate) fn valid_selection(selected: Option<usize>, len: usize) -> Option<usize> {
    selected.filter(|index| *index < len)
}

/// 按 Unicode 字符限制文字，不切断 UTF-8 字节；列表标题的控制字符改为空格，详情保留有限换行。
pub(crate) fn bounded_text(text: &str, chars: usize, lines: usize) -> (String, bool) {
    let mut output = String::new();
    let mut line = 1;
    for (index, character) in text.chars().enumerate() {
        if index >= chars || character == '\n' && lines > 1 && line >= lines {
            output.push_str("...");
            return (output, true);
        }
        if character == '\n' && lines > 1 {
            line += 1;
            output.push(character);
        } else {
            output.push(if character.is_control() {
                ' '
            } else {
                character
            });
        }
    }
    (output, false)
}

/// 仅维护展示身份。每次替换行时，TreeGrid 按 ID 保留展开、焦点与滚动位置。
#[derive(Default)]
pub(crate) struct ValueGrid {
    pub rows: Vec<TreeGridRow>,
    pub count: usize,
    pub truncated: bool,
    pub detail: Option<String>,
}

pub(crate) fn grouped_values(
    model: &DebugInspectionModel,
    selected: Option<TreeGridRowId>,
) -> ValueGrid {
    let mut grid = ValueGrid::default();
    grid.add_scope("instance", &model.instance_values, selected);
    if valid_selection(model.selected_frame, model.frames.len()).is_some() {
        grid.add_scope("frame", &model.frame_values, selected);
    }
    grid
}

impl ValueGrid {
    fn add_scope(&mut self, scope: &str, rows: &[DebugValueRow], selected: Option<TreeGridRowId>) {
        self.truncated |= rows.len() > VALUE_ROWS;
        let mut groups: Vec<(&str, Vec<&DebugValueRow>)> = Vec::new();
        for row in rows.iter().take(VALUE_ROWS) {
            if let Some((_, members)) = groups.iter_mut().find(|(group, _)| *group == row.group) {
                members.push(row);
            } else {
                groups.push((&row.group, vec![row]));
            }
        }
        groups.sort_by_key(|(group, _)| match *group {
            "locals" => 0,
            "parameters" => 1,
            "returns" => 2,
            "temporaries" => 3,
            _ => 4,
        });
        let namespace = TreeGridRowId::new_v5(&TreeGridRowId::NAMESPACE_OID, scope.as_bytes());
        for (group, members) in groups {
            let caption = match group {
                "parameters" => "参数",
                "locals" => "局部变量",
                "returns" => "返回值",
                "temporaries" => "临时值",
                "instance" | "instance_variables" => "实例变量",
                "" => "未分组",
                other => other,
            };
            let (caption, clipped) = bounded_text(caption, 32, 1);
            self.truncated |= clipped;
            let root = TreeGridRowId::new_v5(&namespace, group.as_bytes());
            let count = members.iter().filter(|row| row.depth == 0).count();
            if count == 0 {
                self.truncated = true;
                continue;
            }
            self.count += count;
            self.rows
                .push(TreeGridRow::new(root, [format!("{caption}  {count}")]).with_expanded(true));
            let mut ancestors = Vec::new();
            let mut occurrences = std::collections::BTreeMap::new();
            for row in members {
                // 未收到直接父行时，不把字段误挂在其它变量或组头上。
                if row.depth > ancestors.len() {
                    self.truncated = true;
                    continue;
                }
                ancestors.truncate(row.depth);
                let (parent, parent_name) = ancestors.last().copied().unwrap_or((root, ""));
                let ordinal = occurrences.entry((parent, &row.name)).or_insert(0usize);
                let id =
                    TreeGridRowId::new_v5(&parent, format!("{ordinal}:{}", row.name).as_bytes());
                *ordinal += 1;
                ancestors.push((id, row.name.as_str()));

                // Host 可能传完整字段路径。仅省略已由祖先明确显示的前缀。
                let name = row
                    .name
                    .strip_prefix(parent_name)
                    .filter(|_| !parent_name.is_empty())
                    .and_then(|tail| {
                        tail.strip_prefix('.')
                            .or_else(|| tail.starts_with('[').then_some(tail))
                    })
                    .filter(|tail| !tail.is_empty())
                    .unwrap_or(&row.name);
                let (name, clipped_name) = bounded_text(name, 64, 1);
                let (ty, clipped_type) = bounded_text(&row.type_name, 32, 1);
                let (value, clipped_value) = bounded_text(&row.value, 96, 1);
                let (state, clipped_state) = bounded_text(&row.state, 32, 1);
                self.truncated |= clipped_name || clipped_type || clipped_value || clipped_state;
                if selected == Some(id) {
                    let path = bounded_text(&row.name, 96, 1).0;
                    self.detail = Some(format!("{path}  ·  {ty}  ·  {value}  ·  {state}"));
                }
                let changed = state == "已改变";
                let display = if value.is_empty() || state == "未求值" {
                    state
                } else {
                    value
                };
                let mut projected = TreeGridRow::new(id, [name, ty, display])
                    .with_parent(parent)
                    .with_emphasis(changed);
                if let Some(marker) = row.type_marker {
                    projected = projected.with_cell_marker(1, marker);
                }
                self.rows.push(projected);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{BoundedSemanticsWidget, SemanticsAction, TreeGrid, TreeGridColumn, Widget};

    fn row(group: &str, name: &str, depth: usize) -> DebugValueRow {
        DebugValueRow {
            depth,
            group: group.into(),
            name: name.into(),
            type_name: "Int".into(),
            value: "3".into(),
            ..Default::default()
        }
    }

    fn tree(grid: ValueGrid) -> TreeGrid {
        let mut tree = TreeGrid::new(vec![
            TreeGridColumn::new("名称", 136.),
            TreeGridColumn::new("类型", 68.),
            TreeGridColumn::new("当前值", 104.),
        ]);
        tree.set_rows(grid.rows).unwrap();
        tree.layout(math::Vec2::ZERO, math::Vec2::new(328., 500.));
        tree
    }

    #[test]
    fn groups_keep_real_parentage_and_drop_retired_frame_values() {
        let mut model = DebugInspectionModel {
            frames: vec!["main".into()],
            selected_frame: Some(0),
            instance_values: vec![
                row("instance", "position", 0),
                row("instance", "position.x", 1),
            ],
            frame_values: vec![
                row("parameters", "count", 0),
                row("locals", "a", 0),
                row("locals", "a[0]", 1),
                row("locals", "a[0].x", 2),
                row("locals", "a[1]", 1),
                row("locals", "b", 0),
                row("returns", "result", 0),
            ],
            ..Default::default()
        };
        let values = grouped_values(&model, None);
        assert_eq!(values.count, 5);
        assert!(!values.truncated);
        let mut tree = tree(values);
        let roots = tree.semantics_children();
        assert_eq!(roots.len(), 4);
        assert_eq!(roots[0].semantics.label.as_deref(), Some("实例变量  1"));
        assert_eq!(roots[1].semantics.label.as_deref(), Some("局部变量  2"));
        assert_eq!(roots[2].semantics.label.as_deref(), Some("参数  1"));
        assert_eq!(roots[3].semantics.label.as_deref(), Some("返回值  1"));
        tree.perform_semantics_action(roots[1].children[0].id, &SemanticsAction::Expand)
            .unwrap();
        let roots = tree.semantics_children();
        let items = &roots[1].children[0].children;
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].semantics.label.as_deref(), Some("[0]"));
        tree.perform_semantics_action(items[0].id, &SemanticsAction::Expand)
            .unwrap();
        let roots = tree.semantics_children();
        let field = &roots[1].children[0].children[0].children[0];
        assert_eq!(field.semantics.label.as_deref(), Some("x"));
        model.selected_frame = Some(1);
        assert_eq!(grouped_values(&model, None).count, 1);
    }

    #[test]
    fn unicode_multiline_payloads_and_row_count_are_bounded() {
        let mut value = row("locals", "same name", 0);
        value.value = "值\n".repeat(200);
        let model = DebugInspectionModel {
            frames: vec!["main".into()],
            selected_frame: Some(0),
            frame_values: vec![value; VALUE_ROWS + 2],
            instance_values: vec![row("instance", "orphan", usize::MAX)],
            ..Default::default()
        };
        let values = grouped_values(&model, None);
        assert!(values.truncated);
        assert_eq!(values.count, VALUE_ROWS);
        let tree = tree(values);
        assert_eq!(tree.visible_row_count(), VALUE_ROWS + 1);
        let roots = tree.semantics_children();
        let value = roots[0].children[0].semantics.value.as_ref().unwrap();
        assert!(value.ends_with("..."));
        assert!(value.chars().count() <= 120);
        assert_eq!(value.lines().count(), 2);
        assert_eq!(bounded_text("甲乙丙丁", 3, 1), ("甲乙丙...".into(), true));
        assert_eq!(bounded_text("a\nb\nc", 100, 2), ("a\nb...".into(), true));
        assert_eq!(valid_selection(Some(2), 2), None);
        assert_eq!(valid_selection(None, 2), None);
    }
}
