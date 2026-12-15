//! A frozen document plus a path-copied map of presentation replacements.
//! A root never retains its predecessor. Structural edits start a fresh base.
use super::*;
use blueprint_definition::author_collections::PersistentAuthorMap;
use cell_3d::{
    asset::{AssetData, AssetDocument},
    document::{SceneBehaviorResource, SceneBehaviorTarget, SceneDocument},
    effects::{EffectBehaviorResource, EffectBehaviorTarget},
};
use cell_project::{
    ProjectDocumentPageChanges, ProjectDocumentPageSplice, ProjectDocumentPages,
    ProjectDomainDeltaResult, ProjectDomainWorkingState,
};
use std::{
    borrow::Cow,
    sync::{Arc, OnceLock},
};

pub(super) type Positions = PersistentAuthorMap<(GraphId, NodeId), NodePresentation>;

pub(crate) trait Host: Clone {
    type Resource: Serialize + Clone;
    type Local: Serialize + Clone;
    fn attachment(&self) -> Option<&BehaviorAttachment<Self::Resource, Self::Local>>;
    fn definition_mut(&mut self) -> Option<&mut BlueprintDefinition>;
}

impl Host for SceneDocument {
    type Resource = SceneBehaviorResource;
    type Local = SceneBehaviorTarget;

    fn attachment(&self) -> Option<&BehaviorAttachment<Self::Resource, Self::Local>> {
        self.attachment.as_ref()
    }

    fn definition_mut(&mut self) -> Option<&mut BlueprintDefinition> {
        self.attachment.as_mut()?.inline_definition_mut()
    }
}

impl Host for AssetDocument {
    type Resource = EffectBehaviorResource;
    type Local = EffectBehaviorTarget;

    fn attachment(&self) -> Option<&BehaviorAttachment<Self::Resource, Self::Local>> {
        let AssetData::Effect(effect) = &self.data else {
            return None;
        };
        effect.attachment.as_ref()
    }

    fn definition_mut(&mut self) -> Option<&mut BlueprintDefinition> {
        let AssetData::Effect(effect) = &mut self.data else {
            return None;
        };
        effect.attachment.as_mut()?.inline_definition_mut()
    }
}

pub(crate) struct Document<T> {
    pub(crate) base: Arc<T>,
    positions: Positions,
    // Only the borrowed component API requires a projection tied to this root.
    component: OnceLock<T>,
}

fn apply_positions(definition: &mut BlueprintDefinition, positions: &Positions) {
    // The persistent map is sorted by graph, then node. Visit only moved rows.
    let mut remaining = positions.iter().peekable();
    while let Some((&(graph_id, _), _)) = remaining.peek().copied() {
        let graph = definition
            .graphs
            .iter_mut()
            .find(|graph| graph.id == graph_id)
            .expect("verified move graph");
        while let Some((&(_, id), position)) =
            remaining.next_if(|((owner, _), _)| *owner == graph_id)
        {
            graph.data.presentation.nodes.insert(id, position.clone());
        }
    }
}

impl<T: Host> Document<T> {
    pub(crate) fn new(base: T) -> Self {
        Self {
            base: Arc::new(base),
            positions: Positions::default(),
            component: OnceLock::new(),
        }
    }

    fn materialize(&self) -> T {
        let mut current = (*self.base).clone();
        let definition = current
            .definition_mut()
            .expect("presentation changes require an inline definition");
        apply_positions(definition, &self.positions);
        current
    }

    pub(crate) fn component(&self) -> &T {
        if self.positions.is_empty() {
            return &self.base;
        }
        self.component.get_or_init(|| self.materialize())
    }

    // Encoding and ordinary reducers must not leave a full projection behind in history.
    pub(crate) fn current(&self) -> Cow<'_, T> {
        if self.positions.is_empty() {
            Cow::Borrowed(&self.base)
        } else if let Some(current) = self.component.get() {
            Cow::Borrowed(current)
        } else {
            Cow::Owned(self.materialize())
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_move(
        &self,
        asset: AssetId,
        layout: EmbeddedPageLayout,
        revision: u64,
        encoded_len: usize,
        pages: &ProjectDocumentPages,
        request: &SemanticActionRequest,
        source: &Arc<dyn ProjectDomainWorkingState>,
        install: impl FnOnce(Self, usize) -> Arc<dyn ProjectDomainWorkingState>,
    ) -> Result<Option<ProjectDocumentPageChanges>, ProjectCommandError> {
        let Some(attachment) = self.base.attachment() else {
            return Ok(None);
        };
        let Some(definition) = attachment.inline_definition() else {
            return Ok(None);
        };
        let Some(movement) = try_fast_definition_move(
            asset,
            revision,
            definition,
            &self.positions,
            encoded_len,
            layout.max_body,
            request,
        )?
        else {
            return Ok(None);
        };
        let (candidate, splices) = if movement.updates.is_empty() {
            (source.clone(), Vec::new())
        } else {
            let mut positions = self.positions.clone();
            let graph = definition
                .graph(movement.graph_id)
                .expect("verified move graph");
            for (node, position) in &movement.updates {
                let key = (movement.graph_id, *node);
                positions = if position.same_author_record(&graph.presentation.nodes[node]) {
                    positions.removed(&key).0
                } else {
                    positions.inserted(key, position.clone()).0
                };
            }
            let updated = match update_move_pages(asset, layout, pages, &movement)? {
                Some(updated) => updated,
                None => {
                    // A small inline attachment is one group. Leave the host itself shared.
                    let mut small = attachment.clone();
                    apply_positions(
                        small.inline_definition_mut().expect("inline attachment"),
                        &positions,
                    );
                    let mut updated = pages.clone();
                    *updated
                        .groups
                        .last_mut()
                        .expect("verified attachment group") =
                        encode_unkeyed(asset, layout, layout.attachment_role, &small)?;
                    updated.validate_payload_extent(layout.max_body)?;
                    updated
                }
            };
            let next = Self {
                base: self.base.clone(),
                positions,
                component: OnceLock::new(),
            };
            (
                install(next, movement.encoded_len),
                ProjectDocumentPageSplice::between(pages, updated),
            )
        };
        Ok(Some(ProjectDocumentPageChanges {
            candidate,
            splices,
            result: ProjectDomainDeltaResult {
                delta: serde_json::Value::Null,
                diff: movement.diff,
                reverse_diff: movement.reverse_diff,
            },
        }))
    }
}
