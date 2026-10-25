//! Host 准备的调试展示文字；不持有 VM、作者状态或用户配置。

/// 只读值行；名称、类型、标量文字及脱敏由 Host 提供。
/// 约定帧分组为 `parameters`、`locals`、`returns`、`temporaries`。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DebugValueRow {
    pub group: String,
    pub name: String,
    pub type_name: String,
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
    pub can_watch: bool,
    pub can_record: bool,
    pub truncated: bool,
    pub status: String,
}

const VALUE_ROWS: usize = 16;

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

/// 分组只读 TreeView 行具有独立于 Host 运行查询的展示预算；未知分组保留 Host 标题，不解释为其它值种类。
pub(crate) fn grouped_value_nodes(rows: &[DebugValueRow]) -> (Vec<eui::TreeNode>, bool) {
    if rows.is_empty() {
        return (
            vec![eui::TreeNode::new("无可用值。").with_key("empty")],
            false,
        );
    }
    let mut groups: Vec<(&str, Vec<(usize, &DebugValueRow)>)> = Vec::new();
    for (index, row) in rows.iter().take(VALUE_ROWS).enumerate() {
        if let Some((_, members)) = groups.iter_mut().find(|(group, _)| *group == row.group) {
            members.push((index, row));
        } else {
            groups.push((&row.group, vec![(index, row)]));
        }
    }
    groups.sort_by_key(|(group, _)| match *group {
        "parameters" => 0,
        "locals" => 1,
        "returns" => 2,
        "temporaries" => 3,
        _ => 4,
    });
    let mut roots = Vec::new();
    let mut truncated = rows.len() > VALUE_ROWS;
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
        truncated |= clipped;
        let mut root = eui::TreeNode::new(caption).with_key(format!("group/{}", members[0].0));
        for (index, row) in members {
            let (name, clipped_name) = bounded_text(&row.name, 32, 1);
            let (type_name, clipped_type) = bounded_text(&row.type_name, 24, 1);
            let (value, clipped_value) = bounded_text(&row.value, 64, 1);
            let (state, clipped_state) = bounded_text(&row.state, 32, 1);
            truncated |= clipped_name || clipped_type || clipped_value || clipped_state;
            let mut node = eui::TreeNode::new(name)
                .with_key(format!("value/{index}"))
                .with_secondary(type_name.clone())
                .with_badge(state.clone());
            node.add_child(
                eui::TreeNode::new(format!("类型: {type_name}"))
                    .with_key(format!("value/{index}/type")),
            );
            node.add_child(
                eui::TreeNode::new(format!("值: {value}"))
                    .with_key(format!("value/{index}/scalar")),
            );
            node.add_child(
                eui::TreeNode::new(format!("状态: {state}"))
                    .with_key(format!("value/{index}/state")),
            );
            root.add_child(node);
        }
        roots.push(root);
    }
    if rows.len() > VALUE_ROWS {
        roots.push(eui::TreeNode::new("更多值未展示；已达到展示上限。").with_key("truncated"));
    }
    (roots, truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_keep_host_types_redaction_and_unavailable_states() {
        let rows = [
            DebugValueRow {
                group: "locals".into(),
                name: "message".into(),
                type_name: "Text".into(),
                value: "[redacted]".into(),
                state: "not evaluated".into(),
            },
            DebugValueRow {
                group: "parameters".into(),
                name: "count".into(),
                type_name: "Int".into(),
                value: "3".into(),
                state: "ready".into(),
            },
        ];
        let (roots, truncated) = grouped_value_nodes(&rows);
        assert!(!truncated);
        assert_eq!(roots[0].label, "参数");
        assert_eq!(roots[1].label, "局部变量");
        let parameter = &roots[0].children[0];
        assert_eq!(parameter.label, "count");
        assert_eq!(parameter.secondary.as_deref(), Some("Int"));
        assert_eq!(parameter.badge.as_deref(), Some("ready"));
        assert_eq!(parameter.children[1].label, "值: 3");
        let local = &roots[1].children[0];
        assert_eq!(local.children[0].label, "类型: Text");
        assert_eq!(local.children[1].label, "值: [redacted]");
        assert_eq!(local.children[2].label, "状态: not evaluated");
        assert_eq!(rows[0].value, "[redacted]");
    }

    #[test]
    fn unicode_multiline_payloads_and_row_count_are_bounded() {
        let row = DebugValueRow {
            group: "locals".into(),
            value: "值\n".repeat(200),
            ..Default::default()
        };
        let (roots, truncated) = grouped_value_nodes(&vec![row; 100]);
        assert!(truncated);
        assert!(roots.last().unwrap().label.contains("展示上限"));
        assert_eq!(roots[0].children.len(), VALUE_ROWS);
        for row in &roots[0].children {
            assert_eq!(row.children.len(), 3);
            assert!(row.children[1].label.chars().count() <= 70);
            assert!(!row.children[1].label.contains('\n'));
        }
        assert_eq!(bounded_text("甲乙丙丁", 3, 1), ("甲乙丙...".into(), true));
        assert_eq!(bounded_text("a\nb\nc", 100, 2), ("a\nb...".into(), true));
        assert_eq!(valid_selection(Some(2), 2), None);
        assert_eq!(valid_selection(None, 2), None);
    }
}
