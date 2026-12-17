//! Frozen host shell plus an indexed inline definition. Unprepared adapter calls retain the lightweight presentation overlay.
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
    type Resource: Serialize + DeserializeOwned + Clone;
    type Local: Serialize + DeserializeOwned + Clone;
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
    indexed: Option<(
        blueprint_editor::BlueprintWorkingDefinition,
        blueprint_editor::InlineGraphSize,
    )>,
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
    pub(crate) fn new(
        asset: AssetId,
        mut base: T,
        environment: &blueprint_editor::BlueprintDefinitionEnvironment,
    ) -> Self {
        // Direct codec callers need not own a Project preparation budget. Only
        // install an index after the owning adapter has prepared its environment.
        // Hosts may also admit a larger document than the component codec.
        let indexed = base.definition_mut().and_then(|definition| {
            if environment.semantic_registry().is_err() {
                return None;
            }
            let size = blueprint_editor::InlineGraphSize::measure(definition);
            let bytes = serde_json::to_vec_pretty(definition).ok()?;
            let root = environment.open(asset, &bytes).ok()?;
            // The typed index owns the graph bodies, including authored order.
            // Keep only the host and declaration shell for binding checks.
            definition.graphs = Vec::new();
            Some((root, size))
        });
        Self {
            base: Arc::new(base),
            indexed,
            positions: Positions::default(),
            component: OnceLock::new(),
        }
    }

    fn materialize(&self) -> T {
        let mut current = (*self.base).clone();
        let definition = current
            .definition_mut()
            .expect("presentation changes require an inline definition");
        if let Some((indexed, _)) = &self.indexed {
            *definition = indexed.materialize();
        } else {
            apply_positions(definition, &self.positions);
        }
        current
    }

    pub(crate) fn definition_index(&self) -> Option<&dyn std::any::Any> {
        let (definition, _) = self.indexed.as_ref()?;
        Some(definition)
    }

    pub(crate) fn component(&self) -> &T {
        if self.indexed.is_none() && self.positions.is_empty() {
            return &self.base;
        }
        self.component.get_or_init(|| self.materialize())
    }

    // Encoding and ordinary reducers must not leave a full projection behind in history.
    pub(crate) fn current(&self) -> Cow<'_, T> {
        if self.indexed.is_none() && self.positions.is_empty() {
            Cow::Borrowed(&self.base)
        } else if let Some(current) = self.component.get() {
            Cow::Borrowed(current)
        } else {
            Cow::Owned(self.materialize())
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_edit(
        &self,
        asset: AssetId,
        layout: EmbeddedPageLayout,
        revision: u64,
        encoded_len: usize,
        pages: &ProjectDocumentPages,
        request: &SemanticActionRequest,
        source: &Arc<dyn ProjectDomainWorkingState>,
        extra_indent: usize,
        host: &impl blueprint_editor::behavior::BehaviorHost<T::Resource, T::Local>,
        install: impl FnOnce(Self, usize) -> Arc<dyn ProjectDomainWorkingState>,
    ) -> Result<Option<ProjectDocumentPageChanges>, ProjectCommandError> {
        let Some(attachment) = self.base.attachment() else {
            return Ok(None);
        };
        let Some(definition) = attachment.inline_definition() else {
            return Ok(None);
        };
        if let Some((indexed, size)) = &self.indexed {
            let Some(context) = blueprint_editor::behavior::author_identity::current_context()
            else {
                return Ok(None);
            };
            let start = pages
                .groups
                .partition_point(|page| page.role <= layout.inventory_role);
            if start == 0
                || !(pages.groups[start - 1].role == layout.inventory_role
                    || (start == pages.groups.len()
                        && pages.groups[start - 1].role == layout.attachment_role))
            {
                return Err(invalid("missing inline graph inventory"));
            }
            let native = ProjectDocumentPages {
                groups: native_graph_pages(layout, &pages.groups[start..])?,
            };
            let Some(mut edit) = indexed.prepare_inline_graph_pages(
                revision,
                request,
                &context,
                &native,
                definition,
                &attachment.slot,
                host,
                encoded_len,
                extra_indent,
                *size,
            )?
            else {
                return Ok(None);
            };
            if edit.encoded_len > layout.max_body {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "canonical host exceeds body limit",
                ));
            }
            if edit.rebuild_attachment {
                let insert = if edit.size.compact(EMBEDDED_BLUEPRINT_PAGE_NODE_THRESHOLD) {
                    let next = BehaviorAttachment {
                        slot_id: attachment.slot_id,
                        source: BehaviorSource::Inline {
                            definition: Box::new(edit.definition.materialize()),
                        },
                        slot: attachment.slot.clone(),
                    };
                    vec![encode_unkeyed(
                        asset,
                        layout,
                        layout.attachment_role,
                        &next,
                    )?]
                } else {
                    let (order, mut parts) = edit.definition.initial_inline_pages()?;
                    let mut shell = definition.clone_without_graphs();
                    shell.events = edit.definition.events().cloned().collect();
                    shell.handlers = edit.definition.handlers().cloned().collect();
                    let inventory = GraphInventory {
                        attachment: BehaviorAttachment {
                            slot_id: attachment.slot_id,
                            source: BehaviorSource::Inline {
                                definition: Box::new(shell),
                            },
                            slot: attachment.slot.clone(),
                        },
                        order,
                    };
                    for page in &mut parts {
                        page.role += layout.graph_role_offset;
                    }
                    parts.insert(
                        0,
                        encode_unkeyed(asset, layout, layout.inventory_role, &inventory)?,
                    );
                    parts
                };
                edit.splices.push(ProjectDocumentPageSplice {
                    start: start - 1,
                    remove: 1,
                    insert,
                });
            } else {
                for splice in &mut edit.splices {
                    splice.start += start;
                    for group in &mut splice.insert {
                        group.role += layout.graph_role_offset;
                    }
                }
                if edit.inventory_changed {
                    let mut inventory: GraphInventory<T::Resource, T::Local> = decode_unkeyed(
                        asset,
                        layout,
                        layout.inventory_role,
                        &pages.groups[start - 1],
                    )?;
                    let shell = inventory
                        .attachment
                        .inline_definition_mut()
                        .ok_or_else(|| invalid("missing inline inventory definition"))?;
                    if shell.id != indexed.id()
                        || !shell.events.iter().eq(indexed.events())
                        || !shell.handlers.iter().eq(indexed.handlers())
                    {
                        return Err(invalid("event inventory differs from accepted definition"));
                    }
                    shell.events = edit.definition.events().cloned().collect();
                    shell.handlers = edit.definition.handlers().cloned().collect();
                    edit.splices.insert(
                        0,
                        ProjectDocumentPageSplice {
                            start: start - 1,
                            remove: 1,
                            insert: vec![encode_unkeyed(
                                asset,
                                layout,
                                layout.inventory_role,
                                &inventory,
                            )?],
                        },
                    );
                }
            }
            let candidate = if edit.splices.is_empty() {
                source.clone()
            } else {
                // Splices have original offsets, including the inventory.
                let mut updated = pages.clone();
                for splice in edit.splices.iter().rev() {
                    updated.groups.splice(
                        splice.start..splice.start + splice.remove,
                        splice.insert.iter().cloned(),
                    );
                }
                updated.validate_payload_extent(layout.max_body)?;
                install(
                    Self {
                        base: self.base.clone(),
                        positions: Positions::default(),
                        indexed: Some((edit.definition, edit.size)),
                        component: OnceLock::new(),
                    },
                    edit.encoded_len,
                )
            };
            return Ok(Some(ProjectDocumentPageChanges {
                candidate,
                splices: edit.splices,
                result: edit.result,
            }));
        }
        if !matches!(
            request.operation.as_str(),
            "blueprint.node_move" | "blueprint.nodes_move"
        ) {
            return Ok(None);
        }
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
                indexed: None,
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
