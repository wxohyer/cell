use blueprint_definition::{
    BehaviorAttachment, BehaviorSlot, BehaviorSource, BlueprintDefinition, GraphData,
    GraphDefinition, NodeData, NodeTemplate,
};
use blueprint_editor::{GraphTarget, node_semantic_ref};
use cell_3d::asset::{AssetData, AssetDocument};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_semantics::*;
use db::*;
use std::collections::BTreeMap;

pub(super) struct FixtureBudget;

impl ProjectDomainPreparationBudget for FixtureBudget {
    fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<(), ProjectCommandError> {
        Ok(())
    }
}

pub(super) const CAMPFIRE: &[u8] =
    include_bytes!("../../../../three_d/src/effects/fixtures/campfire.fx");

pub(super) fn n(s: &str) -> SemanticName {
    s.parse().unwrap()
}

pub(super) fn build_inline_definition(
    ids: &mut SequenceIdGenerator,
    asset: AssetId,
    node_count: usize,
) -> (BlueprintDefinition, SemanticRef) {
    let def_id = ids.generate();
    let graph_id = ids.generate();
    let mut definition = BlueprintDefinition::new(def_id);
    let mut data = GraphData::default();
    let mut first_node = None;
    for i in 0..node_count {
        let node_id = ids.generate();
        if first_node.is_none() {
            first_node = Some(node_id);
        }
        let mut node = NodeData::new(node_id, NodeTemplate::Float);
        node.title = format!("Param_{i:03}");
        data.push_node(node, [(i % 12) as f32 * 180.0, (i / 12) as f32 * 120.0]);
    }
    definition.graphs.push(GraphDefinition {
        id: graph_id,
        name: "Main".into(),
        locals: vec![],
        data,
    });
    let target = node_semantic_ref(
        asset.into_raw(),
        GraphTarget::Definition {
            definition: def_id,
            graph: graph_id,
        },
        first_node.unwrap(),
    );
    (definition, target)
}

pub(super) fn build_effect_with_embedded_blueprint(
    ids: &mut SequenceIdGenerator,
    asset: AssetId,
    node_count: usize,
) -> (Vec<u8>, SemanticRef) {
    let mut doc = AssetDocument::decode(CAMPFIRE).unwrap();
    let AssetData::Effect(effect) = &mut doc.data else {
        panic!("expected effect");
    };
    let (definition, target) = build_inline_definition(ids, asset, node_count);
    effect.attachment = Some(BehaviorAttachment {
        slot_id: ids.generate(),
        source: BehaviorSource::Inline {
            definition: Box::new(definition),
        },
        slot: BehaviorSlot::default(),
    });
    (doc.encode().unwrap(), target)
}

pub(super) fn move_request(
    ids: &mut SequenceIdGenerator,
    target: &SemanticRef,
    revision: u64,
    step: usize,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: ids.generate(),
        target: target.clone(),
        operation: n("blueprint.node_move"),
        expected_revision: Some(revision),
        dry_run: false,
        arguments: BTreeMap::from([
            (
                n("blueprint.position_x"),
                SemanticValue::Number(100.0 + step as f64 * 4.0),
            ),
            (
                n("blueprint.position_y"),
                SemanticValue::Number(200.0 + step as f64 * 2.0),
            ),
        ]),
    }
}

pub(super) fn apply_splices_to_pages(
    pages: &mut ProjectDocumentPages,
    splices: Vec<ProjectDocumentPageSplice>,
) {
    for splice in splices.into_iter().rev() {
        let end = splice.start + splice.remove;
        pages.groups.splice(splice.start..end, splice.insert);
    }
}
