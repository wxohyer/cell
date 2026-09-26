//! Pure UI author command planning. The ProjectSession host supplies the
//! request ID, frozen revision, permission context and transaction boundary.
use std::collections::BTreeMap;

use cell_project::ProjectSessionErrorCode;
use cell_semantics::{SemanticName, SemanticValue};
use db::AssetId;

use crate::{NodeId, UiProjectAdapter, layout_document::StoredSlot, project_adapter::widget_ref};

pub struct UiAuthorCommandPlan {
    pub asset: AssetId,
    pub target: NodeId,
    pub operation: &'static str,
    pub arguments: BTreeMap<SemanticName, SemanticValue>,
}

#[derive(Debug)]
pub struct UiAuthorPlanError {
    pub code: ProjectSessionErrorCode,
    pub message: String,
}

impl UiAuthorPlanError {
    fn new(code: ProjectSessionErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("static UI author command name")
}

impl UiAuthorCommandPlan {
    pub fn layout_set(
        asset: Option<AssetId>,
        edits: Vec<(NodeId, StoredSlot)>,
    ) -> Result<Self, UiAuthorPlanError> {
        let target = edits.first().map(|edit| edit.0).ok_or_else(|| {
            UiAuthorPlanError::new(ProjectSessionErrorCode::InvalidRequest, "布局编辑为空")
        })?;
        let asset = asset.ok_or_else(|| {
            UiAuthorPlanError::new(ProjectSessionErrorCode::InvalidTarget, "未打开 UI 资源")
        })?;
        let values = edits
            .into_iter()
            .map(|(node, slot)| {
                let slot = UiProjectAdapter::slot_value(&slot).map_err(|error| {
                    UiAuthorPlanError::new(
                        ProjectSessionErrorCode::InvalidRequest,
                        error.to_string(),
                    )
                })?;
                Ok(SemanticValue::Object(BTreeMap::from([
                    (
                        name("ui.node"),
                        SemanticValue::Reference(Box::new(widget_ref(asset, node))),
                    ),
                    (name("ui.slot"), slot),
                ])))
            })
            .collect::<Result<Vec<_>, UiAuthorPlanError>>()?;
        Ok(Self {
            asset,
            target,
            operation: "ui.layout_set",
            arguments: BTreeMap::from([(name("ui.edits"), SemanticValue::List(values))]),
        })
    }

    pub fn delete_nodes(
        asset: Option<AssetId>,
        nodes: Vec<NodeId>,
    ) -> Result<Self, UiAuthorPlanError> {
        let target = nodes.first().copied().ok_or_else(|| {
            UiAuthorPlanError::new(ProjectSessionErrorCode::InvalidTarget, "请先选择 UI 节点")
        })?;
        let asset = asset.ok_or_else(|| {
            UiAuthorPlanError::new(ProjectSessionErrorCode::InvalidTarget, "未打开 UI 资源")
        })?;
        let values = nodes
            .into_iter()
            .map(|node| SemanticValue::Reference(Box::new(widget_ref(asset, node))))
            .collect();
        Ok(Self {
            asset,
            target,
            operation: "ui.widget_delete",
            arguments: BTreeMap::from([(name("ui.nodes"), SemanticValue::List(values))]),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout_document::{StoredAlign, StoredItemLayout};
    use cell_id::IdGeneratorExt;

    #[test]
    fn delete_plan_keeps_every_node_bound_to_the_selected_asset() {
        let mut ids = cell_id::SystemIdGenerator;
        let asset: AssetId = ids.generate();
        let first: NodeId = ids.generate();
        let second: NodeId = ids.generate();
        let plan = UiAuthorCommandPlan::delete_nodes(Some(asset), vec![first, second]).unwrap();
        assert_eq!(plan.target, first);
        let SemanticValue::List(nodes) = &plan.arguments[&name("ui.nodes")] else {
            panic!("node references must be a list");
        };
        assert_eq!(nodes.len(), 2);
        for (value, node) in nodes.iter().zip([first, second]) {
            assert_eq!(
                value,
                &SemanticValue::Reference(Box::new(widget_ref(asset, node)))
            );
        }
        assert!(matches!(
            UiAuthorCommandPlan::delete_nodes(None, vec![first]),
            Err(UiAuthorPlanError {
                code: ProjectSessionErrorCode::InvalidTarget,
                ..
            })
        ));
    }

    #[test]
    fn layout_plan_rejects_an_invalid_later_slot_without_emitting_a_partial_command() {
        let mut ids = cell_id::SystemIdGenerator;
        let asset: AssetId = ids.generate();
        let first: NodeId = ids.generate();
        let second: NodeId = ids.generate();
        let slot = StoredSlot::Overlay {
            item: StoredItemLayout::default(),
            horizontal: StoredAlign::Start,
            vertical: StoredAlign::Start,
        };
        let plan = UiAuthorCommandPlan::layout_set(Some(asset), vec![(first, slot)]).unwrap();
        assert_eq!(plan.target, first);
        assert_eq!(plan.operation, "ui.layout_set");
        let SemanticValue::List(edits) = &plan.arguments[&name("ui.edits")] else {
            panic!("layout edits must be a list");
        };
        let SemanticValue::Object(fields) = &edits[0] else {
            panic!("layout edit must contain a node and slot");
        };
        assert_eq!(
            fields[&name("ui.node")],
            SemanticValue::Reference(Box::new(widget_ref(asset, first)))
        );
        let mut invalid = slot;
        if let StoredSlot::Overlay { item, .. } = &mut invalid {
            item.min[0] = -1.;
        }
        assert!(matches!(
            UiAuthorCommandPlan::layout_set(Some(asset), vec![(first, slot), (second, invalid)]),
            Err(UiAuthorPlanError {
                code: ProjectSessionErrorCode::InvalidRequest,
                ..
            })
        ));
    }
}
