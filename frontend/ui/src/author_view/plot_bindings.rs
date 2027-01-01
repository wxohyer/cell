//! 可丢弃的曲线来源表单；完整绑定通过一次命令提交。
use super::*;
use crate::inspector_schema::{UiInspectorEditorKind as Editor, UiInspectorFieldSpec};
use ui_editor::plot_authoring::*;

fn row(
    key: String,
    label: String,
    value: String,
    editor: Editor,
    choices: Vec<(String, String)>,
) -> UiInspectorFieldSpec {
    UiInspectorFieldSpec {
        key,
        label,
        value,
        editor,
        choices,
        attribute: None,
        mixed: false,
        min: None,
        max: None,
        step: None,
        unit: None,
        tooltip: None,
        default_value: None,
    }
}
fn catalog(state: &State, target: UiNodeId) -> Option<Arc<PlotFunctionCatalog>> {
    let document = state.document.as_ref()?;
    let attachment = document.attachment.as_ref()?;
    if let Some(definition) = attachment.source.inline_definition() {
        return PlotFunctionCatalog::from_definition(target, attachment.slot_id, definition, None)
            .ok()
            .map(Arc::new);
    }
    state
        .plot
        .catalog
        .as_ref()
        .filter(|(_, c)| {
            c.target == target
                && c.behavior_slot == attachment.slot_id
                && c.definition == attachment.source.definition_id()
        })
        .map(|(_, c)| c.clone())
}
pub(super) fn fields(state: &State) -> Vec<UiInspectorFieldSpec> {
    let Some(document) = &state.document else {
        return vec![];
    };
    let Some(target) = state.selected.filter(|id| document.nodes[id].tag == "Plot") else {
        return vec![];
    };
    if state.selected_nodes.len() > 1 {
        return vec![];
    }
    let mut rows = vec![row(
        "plot.section".into(),
        "曲线源".into(),
        "函数 → Plot".into(),
        Editor::Heading,
        vec![],
    )];
    if document
        .attachment
        .as_ref()
        .is_some_and(|a| a.source.inline_definition().is_none())
    {
        rows.push(row(
            "plot.reload".into(),
            "共享来源".into(),
            String::new(),
            Editor::Choice,
            vec![
                (String::new(), "通过 Project 读取".into()),
                ("reload".into(), "重新读取函数目录".into()),
            ],
        ));
    }
    for curve in document
        .plot_curves
        .iter()
        .filter(|curve| curve.target == target)
    {
        rows.push(row(
            format!("plot.source.{}", curve.id),
            curve.label.clone(),
            format!(
                "f(x, {} 个参数) → y{} → Plot",
                curve.parameters.len(),
                if curve.valid.is_some() { ", valid" } else { "" }
            ),
            Editor::ReadOnly,
            vec![],
        ));
        rows.push(row(
            format!("plot.remove.{}", curve.id),
            "系列操作".into(),
            "keep".into(),
            Editor::Choice,
            vec![
                ("keep".into(), "保留曲线".into()),
                ("remove".into(), "移除绑定".into()),
            ],
        ));
    }
    let Some(catalog) = catalog(state, target) else {
        rows.push(row(
            "plot.hint".into(),
            "函数来源".into(),
            state
                .plot
                .catalog_error
                .clone()
                .unwrap_or_else(|| "请先在行为面板创建函数；共享来源正在通过项目读取".into()),
            Editor::ReadOnly,
            vec![],
        ));
        return rows;
    };
    if document
        .plot_curves
        .iter()
        .filter(|curve| curve.target == target)
        .count()
        >= 4
    {
        return rows;
    }
    let mut candidates = vec![(String::new(), "选择 Pure 数值函数…".into())];
    candidates.extend(catalog.functions.iter().map(|f| {
        (
            f.id.to_string(),
            format!(
                "{}({}) → {}",
                f.name,
                f.inputs
                    .iter()
                    .map(|p| p.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                f.outputs
                    .iter()
                    .map(|p| p.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )
    }));
    let draft = state
        .plot
        .draft
        .as_ref()
        .filter(|draft| draft.target == target);
    rows.push(row(
        "plot.function".into(),
        "添加函数".into(),
        draft.map(|d| d.function.to_string()).unwrap_or_default(),
        Editor::Choice,
        candidates,
    ));
    if let Some(draft) = draft {
        if let Some(function) = catalog.functions.iter().find(|f| f.id == draft.function) {
            rows.push(row(
                "plot.x".into(),
                "自变量 x".into(),
                draft.x.to_string(),
                Editor::Choice,
                function
                    .inputs
                    .iter()
                    .map(|p| (p.id.to_string(), p.name.clone()))
                    .collect(),
            ));
            rows.push(row(
                "plot.y".into(),
                "函数值 y".into(),
                draft.y.to_string(),
                Editor::Choice,
                function
                    .outputs
                    .iter()
                    .filter(|p| p.data_type == PinType::Number)
                    .map(|p| (p.id.to_string(), p.name.clone()))
                    .collect(),
            ));
            if let Some(valid) = draft.valid {
                rows.push(row(
                    "plot.valid".into(),
                    "有效性 valid".into(),
                    valid.to_string(),
                    Editor::Choice,
                    function
                        .outputs
                        .iter()
                        .filter(|p| p.data_type == PinType::Boolean)
                        .map(|p| (p.id.to_string(), p.name.clone()))
                        .collect(),
                ));
            }
            for port in function.inputs.iter().filter(|p| p.id != draft.x) {
                let mut choices = vec![(String::new(), "选择系数变量…".into())];
                choices.extend(
                    catalog
                        .variables
                        .iter()
                        .map(|v| (v.id.to_string(), v.name.clone())),
                );
                rows.push(row(
                    format!("plot.parameter.{}", port.id),
                    format!("参数 {} ←", port.name),
                    draft
                        .parameters
                        .get(&port.id)
                        .map(ToString::to_string)
                        .unwrap_or_default(),
                    Editor::Choice,
                    choices,
                ));
            }
            rows.push(row(
                "plot.confirm".into(),
                "绑定操作".into(),
                String::new(),
                Editor::Choice,
                vec![
                    (String::new(), "配置完成后连接".into()),
                    ("apply".into(), "连接函数到 Plot".into()),
                    ("cancel".into(), "取消草稿".into()),
                ],
            ));
        }
    }
    rows
}

pub(super) fn submit(
    state: &mut State,
    key: &str,
    value: &str,
) -> Result<Option<UiAuthorAction>, String> {
    let document = state.document.as_ref().ok_or("未打开 UI 文档")?;
    let target = state.selected.ok_or("未选择 Plot")?;
    if document.nodes[&target].tag != "Plot" {
        return Err("目标不是 Plot".into());
    }
    if key == "plot.reload" {
        return Ok(
            (value == "reload").then_some(UiAuthorAction::ReloadPlotCatalog {
                node: target,
                revision: state.revision,
            }),
        );
    }
    let action = if let Some(id) = key.strip_prefix("plot.remove.") {
        if value != "remove" {
            return Ok(None);
        }
        let series: PlotSeriesId = id.parse().map_err(|_| "无效系列身份")?;
        if !document
            .plot_curves
            .iter()
            .any(|c| c.id == series && c.target == target)
        {
            return Err("曲线已变化".into());
        }
        Some(UiAuthorAction::RemovePlotCurve {
            node: target,
            revision: state.revision,
            series,
        })
    } else {
        let catalog = catalog(state, target).ok_or("函数目录尚未就绪或来源已失效")?;
        match key {
            "plot.function" => {
                if value.is_empty() {
                    state.plot.draft = None;
                } else {
                    let function: ExportId = value.parse().map_err(|_| "无效函数身份")?;
                    let f = catalog
                        .functions
                        .iter()
                        .find(|f| f.id == function)
                        .ok_or("函数签名不满足数值绘图要求")?;
                    let x = f.inputs.first().ok_or("函数签名缺少输入端口")?.id;
                    let y = f
                        .outputs
                        .iter()
                        .find(|p| p.data_type == PinType::Number)
                        .ok_or("函数签名缺少 Number 输出端口")?
                        .id;
                    state.plot.draft = Some(PlotBindingDraft {
                        target,
                        function,
                        x,
                        y,
                        valid: f
                            .outputs
                            .iter()
                            .find(|p| p.data_type == PinType::Boolean)
                            .map(|p| p.id),
                        parameters: Default::default(),
                    });
                }
                None
            }
            "plot.confirm" if value == "cancel" => {
                state.plot.draft = None;
                None
            }
            "plot.confirm" if value == "apply" => {
                let draft = state.plot.draft.as_ref().ok_or("请先选择函数")?;
                Some(UiAuthorAction::CreatePlotCurve {
                    revision: state.revision,
                    catalog_token: state.plot.catalog.as_ref().map(|(token, _)| *token),
                    curve: draft.creation(&catalog)?,
                })
            }
            "plot.x" | "plot.y" | "plot.valid" => {
                let port: PortId = value.parse().map_err(|_| "无效函数端口身份")?;
                let draft = state.plot.draft.as_mut().ok_or("请先选择函数")?;
                let f = catalog
                    .functions
                    .iter()
                    .find(|f| f.id == draft.function)
                    .ok_or("函数已变化")?;
                match key {
                    "plot.x" if f.inputs.iter().any(|p| p.id == port) => {
                        draft.x = port;
                        draft.parameters.clear();
                    }
                    "plot.y"
                        if f.outputs
                            .iter()
                            .any(|p| p.id == port && p.data_type == PinType::Number) =>
                    {
                        draft.y = port
                    }
                    "plot.valid"
                        if f.outputs
                            .iter()
                            .any(|p| p.id == port && p.data_type == PinType::Boolean) =>
                    {
                        draft.valid = Some(port)
                    }
                    _ => return Err("端口类型或所属函数不匹配".into()),
                }
                None
            }
            key if key.starts_with("plot.parameter.") => {
                let port: PortId = key[15..].parse().map_err(|_| "无效参数身份")?;
                let draft = state.plot.draft.as_mut().ok_or("请先选择函数")?;
                if value.is_empty() {
                    draft.parameters.remove(&port);
                } else {
                    let variable: VariableId = value.parse().map_err(|_| "无效系数变量身份")?;
                    if !catalog.variables.iter().any(|v| v.id == variable) {
                        return Err("需要 Number 系数变量".into());
                    }
                    draft.parameters.insert(port, variable);
                }
                None
            }
            _ => return Err("无效曲线源字段".into()),
        }
    };
    state.epoch = state.epoch.wrapping_add(1);
    Ok(action)
}
