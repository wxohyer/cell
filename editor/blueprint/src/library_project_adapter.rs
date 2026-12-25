//! Library code is a real asset and its abstract binding declarations never
//! contain the host Widget/entity identity.
use crate::behavior::*;
use crate::*;
use cell_id::IdGeneratorExt;
use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult, ProjectDomainDescriptors,
    ProjectDomainRelationCheck, ProjectDomainSchema, ProjectErrorCode,
};
use cell_semantics::*;
use db::{AssetId, AssetKind};
use std::collections::BTreeMap;
fn error(text: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, text)
}
struct LibraryHost<'a> {
    document: Option<cell_id::CellId>,
    library: &'a library_document::LibraryDocument,
}
impl BehaviorHost<cell_project::ProjectDomainAssetReference, BindingId> for LibraryHost<'_> {
    fn is_ui_resource_binding(
        &self,
        binding: BindingId,
        _: Option<&cell_project::ProjectDomainAssetReference>,
    ) -> bool {
        matches!(
            self.library.requirements.bindings.get(&binding),
            Some(BindingRequirement::Resource {
                resource_kind: ResourceKind::Ui,
                ..
            })
        )
    }
    fn library_host_kind(&self) -> Option<blueprint_definition::LibraryHostKind> {
        Some(self.library.requirements.host_kind)
    }
    fn local_object_kind(
        &self,
        binding: &BindingId,
    ) -> Result<blueprint_definition::ObjectKind, ProjectCommandError> {
        match self.library.requirements.bindings.get(binding) {
            Some(BindingRequirement::Local { object_kind }) => Ok(*object_kind),
            _ => Err(error("Library target requires its declared local category")),
        }
    }
    fn abstract_local(&self, binding: BindingId) -> Result<Option<BindingId>, ProjectCommandError> {
        Ok(matches!(
            self.library.requirements.bindings.get(&binding),
            Some(BindingRequirement::Local { .. })
        )
        .then_some(binding))
    }
    fn abstract_binding_for_local(&self, target: &BindingId) -> Option<BindingId> {
        Some(*target)
    }
    fn local_from_reference(
        &self,
        reference: &SemanticRef,
    ) -> Result<BindingId, ProjectCommandError> {
        let document = self
            .document
            .ok_or_else(|| error("Library author owner identity unavailable"))?;
        let binding = self
            .library
            .definition
            .bindings
            .iter()
            .find(|b| {
                member_ref(document, self.library.definition.id, "bindings", b.id) == *reference
            })
            .map(|b| b.id)
            .ok_or_else(|| {
                error(
                    "Library target requires complete abstract binding Ref, never a Widget/entity",
                )
            })?;
        self.validate_local(&binding)?;
        Ok(binding)
    }
    fn validate_local(&self, binding: &BindingId) -> Result<(), ProjectCommandError> {
        if matches!(
            self.library.requirements.bindings.get(binding),
            Some(BindingRequirement::Local { .. })
        ) {
            Ok(())
        } else {
            Err(error("library local parameter missing"))
        }
    }
    fn resource_from_value(
        &self,
        value: &SemanticValue,
    ) -> Result<cell_project::ProjectDomainAssetReference, ProjectCommandError> {
        parse_resource_reference(value)
    }
    fn validate_resource(
        &self,
        _: &cell_project::ProjectDomainAssetReference,
    ) -> Result<(), ProjectCommandError> {
        Ok(())
    }
    fn event_schema(
        &self,
        event: &str,
        target: Option<&BindingId>,
    ) -> Result<Vec<EventParameterSpec>, ProjectCommandError> {
        let family = self.library.requirements.host_kind;
        let allowed = match family {
            LibraryHostKind::Utility => &[][..],
            LibraryHostKind::Blueprint => &["blueprint.ready", "blueprint.closed"][..],
            LibraryHostKind::Ui => &[
                "ui.mount",
                "ui.unmount",
                "ui.activate",
                "ui.value_changed",
                "ui.edit_confirmed",
                "ui.submitted",
            ][..],
            LibraryHostKind::Scene => &["scene.ready", "scene.closed", "audio.ended"][..],
            LibraryHostKind::Prefab => &["prefab.ready", "prefab.closed", "audio.ended"][..],
            LibraryHostKind::Effect => &["effect.ready", "effect.closed", "effect.completed"][..],
        };
        if !allowed.contains(&event) {
            return Err(error("unknown library host capability"));
        }
        if event == "audio.ended" {
            let target = target
                .ok_or_else(|| error("audio.ended requires an abstract AudioSource parameter"))?;
            if !matches!(
                self.library.requirements.bindings.get(target),
                Some(BindingRequirement::Local {
                    object_kind: blueprint_definition::ObjectKind::AudioSource
                })
            ) {
                return Err(error(
                    "audio.ended requires an AudioSource binding requirement",
                ));
            }
            return Ok(vec![
                EventParameterSpec {
                    name: "serial".into(),
                    data_type: PinType::Integer,
                },
                EventParameterSpec {
                    name: "reason".into(),
                    data_type: PinType::Text,
                },
            ]);
        }
        if !matches!(
            event,
            "ui.activate" | "ui.value_changed" | "ui.edit_confirmed" | "ui.submitted"
        ) {
            if target.is_some() {
                return Err(error("lifecycle has no target"));
            }
            return Ok(vec![]);
        }
        let target = target.ok_or_else(|| error("UI event requires abstract local parameter"))?;
        self.validate_local(target)?;
        if event == "ui.activate" {
            return Ok(vec![]);
        }
        let handler = self
            .library
            .definition
            .handlers
            .iter()
            .find(|h| h.host_event == event && h.target == Some(*target));
        let Some(handler) = handler else {
            return Ok(vec![EventParameterSpec {
                name: "value".into(),
                data_type: PinType::String,
            }]);
        };
        let params = &self
            .library
            .definition
            .events
            .iter()
            .find(|e| e.id == handler.event)
            .ok_or_else(|| error("event declaration missing"))?
            .parameters;
        if params.len() != 1
            || params[0].name != "value"
            || !matches!(
                params[0].data_type,
                PinType::String | PinType::Number | PinType::Boolean
            )
            || (event == "ui.submitted" && params[0].data_type != PinType::String)
        {
            return Err(error(
                "library UI event payload is not a registered typed contract",
            ));
        }
        Ok(params
            .iter()
            .map(|p| EventParameterSpec {
                name: p.name.clone(),
                data_type: p.data_type,
            })
            .collect())
    }
}
pub struct BlueprintLibraryProjectAdapter;
impl BlueprintLibraryProjectAdapter {
    pub fn new() -> Self {
        Self
    }
    fn view_body(
        &self,
        document: &library_document::LibraryDocument,
    ) -> EmbeddedBehavior<cell_project::ProjectDomainAssetReference, BindingId> {
        EmbeddedBehavior {
            definition: document.definition.clone(),
            slot: BehaviorSlot::default(),
        }
    }
    fn snapshot(
        &self,
        asset: AssetId,
        revision: u64,
        document: &library_document::LibraryDocument,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let host = LibraryHost {
            document: Some(asset.into_raw()),
            library: document,
        };
        let mut snapshot = shared_behavior_snapshot(
            asset.into_raw(),
            revision,
            Some(&self.view_body(document)),
            &host,
        )?;
        snapshot.domain = self.domain();
        crate::library_authoring::append_snapshot(&mut snapshot, asset.into_raw(), document)?;
        for node in &mut snapshot.nodes {
            node.affordances.retain(|a| {
                !matches!(
                    a.operation.as_str(),
                    "behavior.remove"
                        | "behavior.resource_bind"
                        | "behavior.local_bind"
                        | "behavior.slot_initial_set"
                        | "behavior.slot_initial_remove"
                        | "behavior.local_reference_create"
                        | "behavior.binding_create"
                        | "behavior.binding_remove"
                )
            });
        }
        Ok(snapshot)
    }
}
impl Default for BlueprintLibraryProjectAdapter {
    fn default() -> Self {
        Self::new()
    }
}
impl ProjectDomainAdapter for BlueprintLibraryProjectAdapter {
    fn supports_document_project_creation(&self) -> bool {
        true
    }

    fn initial_document_size_upper_bound(&self) -> Option<usize> {
        Some(32 * 1024)
    }

    fn encode_document_pages(
        &self,
        _asset: AssetId,
        kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<cell_project::ProjectDocumentPages, ProjectCommandError> {
        if !self.supports(kind) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "blueprint library kind mismatch",
            ));
        }
        self.validate_document(bytes)?;
        Ok(cell_project::ProjectDocumentPages {
            groups: vec![cell_project::ProjectDocumentPageGroup {
                role: 1,
                first: [0; 16],
                last: [0; 16],
                chunks: std::sync::Arc::from([bytes.to_vec()]),
            }],
        })
    }

    fn open_document_pages(
        &self,
        asset: AssetId,
        kind: &AssetKind,
        pages: &cell_project::ProjectDocumentPages,
    ) -> Result<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>, ProjectCommandError>
    {
        if !self.supports(kind) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "blueprint library kind mismatch",
            ));
        }
        let [group] = pages.groups.as_slice() else {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "blueprint library document expects one page group",
            ));
        };
        if group.role != 1 || group.chunks.len() != 1 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "blueprint library page group shape mismatch",
            ));
        }
        self.open_working_state(asset, &group.chunks[0])?
            .ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "blueprint library working state unavailable",
                )
            })
    }

    fn prepare_document_page_edit(
        &self,
        asset: AssetId,
        revision: u64,
        source: &std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>,
        pages: &cell_project::ProjectDocumentPages,
        request: &SemanticActionRequest,
    ) -> Result<cell_project::ProjectDocumentPageEdit, ProjectCommandError> {
        let [group] = pages.groups.as_slice() else {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "blueprint library document expects one page group",
            ));
        };
        if group.role != 1 || group.chunks.len() != 1 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "blueprint library page group shape mismatch",
            ));
        }
        let applied = self.apply_action(asset, &group.chunks[0], revision, request)?;
        let changed = applied.bytes != group.chunks[0];
        let candidate = if changed {
            self.open_working_state(asset, &applied.bytes)?
                .ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::InvalidRequest,
                        "blueprint library working state unavailable",
                    )
                })?
        } else {
            std::sync::Arc::clone(source)
        };
        let replacement = changed.then(|| {
            (
                0,
                cell_project::ProjectDocumentPageGroup {
                    role: 1,
                    first: [0; 16],
                    last: [0; 16],
                    chunks: std::sync::Arc::from([applied.bytes]),
                },
            )
        });
        Ok(cell_project::ProjectDocumentPageEdit {
            candidate,
            result: cell_project::ProjectDomainDeltaResult {
                delta: serde_json::Value::Null,
                diff: applied.diff,
                reverse_diff: applied.reverse_diff,
            },
            replacement,
        })
    }

    fn prepare_document_resource_page_changes(
        &self,
        revision: u64,
        source: &std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>,
        pages: &cell_project::ProjectDocumentPages,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDocumentPageChanges, ProjectCommandError> {
        let current = source.encode();
        let applied =
            self.apply_action_with_sources(context.asset(), &current, revision, request, sources)?;
        let candidate = self
            .open_working_state(context.asset(), &applied.bytes)?
            .ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "blueprint library working state unavailable",
                )
            })?;
        let after = self.encode_document_pages(
            context.asset(),
            &AssetKind::Custom("blueprint_library".into()),
            &applied.bytes,
        )?;
        let splices = cell_project::ProjectDocumentPageSplice::between(pages, after);
        Ok(cell_project::ProjectDocumentPageChanges {
            candidate,
            result: cell_project::ProjectDomainDeltaResult {
                delta: serde_json::Value::Null,
                diff: applied.diff,
                reverse_diff: applied.reverse_diff,
            },
            splices,
        })
    }

    fn validate_persisted_delta(
        &self,
        asset: AssetId,
        schema: &str,
        delta: &serde_json::Value,
    ) -> Result<(), ProjectCommandError> {
        if schema != crate::program_adapter::incremental::LIBRARY_SCHEMA {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "persistent working schema differs",
            ));
        }
        if delta.get("topology").is_some() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "standalone topology delta is unavailable for Library",
            ));
        }
        crate::validate_persisted_blueprint_delta(asset, delta)?;
        Ok(())
    }

    fn supports_noop_action(&self, request: &SemanticActionRequest) -> bool {
        request.operation.as_str() == "blueprint.library_error_mode"
            || crate::function_library::is_context_request(request)
            || crate::function_library::is_override_request(request)
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(crate::program_adapter::incremental::LIBRARY_SCHEMA)
    }
    fn open_working_state(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<
        Option<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>>,
        ProjectCommandError,
    > {
        self.validate_document(bytes)?;
        crate::program_adapter::incremental::open_library(
            asset,
            bytes,
            self.referenced_assets(bytes)?,
        )
    }
    fn query_source_requirements(
        &self,
        _asset: AssetId,
        bytes: &[u8],
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        let mut saved = vec![];
        let mut author = vec![];
        for reference in self.referenced_assets(bytes)? {
            if let Some(pin) = reference.pinned_revision {
                if descriptors.get(reference.asset, Some(pin)).is_none() {
                    saved.push(reference);
                }
            } else if descriptors.get_author(reference.asset).is_none() {
                author.push(reference);
            }
        }
        Ok(crate::public_interface::merge_relation_checks([
            ProjectDomainRelationCheck::Require(saved),
            ProjectDomainRelationCheck::RequireAuthor(author),
        ]))
    }
    fn action_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        request: &SemanticActionRequest,
        sources: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        Ok(crate::public_interface::merge_relation_checks([
            self.query_source_requirements(asset, bytes, sources)?,
            crate::function_library::request_source_requirements(request, sources)?,
        ]))
    }
    fn query_snapshot_with_sources(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let mut snapshot = self.query_snapshot_with_project(project, asset, bytes, revision)?;
        let invalid = match self.validate_relations(asset, bytes, descriptors) {
            Ok(ProjectDomainRelationCheck::Complete) => None,
            Ok(_) => Some("public source proofs are not ready".to_owned()),
            Err(error) => Some(error.message),
        };
        if let Some(reason) = invalid {
            for node in &mut snapshot.nodes {
                if node.properties.contains_key(
                    &"behavior.public_state"
                        .parse::<cell_semantics::SemanticName>()
                        .unwrap(),
                ) {
                    node.properties.insert(
                        "behavior.public_state".parse().unwrap(),
                        SemanticProperty {
                            value: SemanticValue::Text("not_ready".into()),
                            mutable: false,
                            sensitive: false,
                        },
                    );
                    node.properties.insert(
                        "behavior.public_state".parse().unwrap(),
                        SemanticProperty {
                            value: SemanticValue::Text("ready".into()),
                            mutable: false,
                            sensitive: false,
                        },
                    );
                    node.properties.insert(
                        "behavior.public_reason".parse().unwrap(),
                        SemanticProperty {
                            value: SemanticValue::Null,
                            mutable: false,
                            sensitive: false,
                        },
                    );
                    node.properties.insert(
                        "behavior.public_signature".parse().unwrap(),
                        SemanticProperty {
                            value: SemanticValue::Null,
                            mutable: false,
                            sensitive: false,
                        },
                    );
                    node.properties.insert(
                        "behavior.public_reason".parse().unwrap(),
                        SemanticProperty {
                            value: SemanticValue::Text(reason.clone()),
                            mutable: false,
                            sensitive: false,
                        },
                    );
                }
            }
        }
        Ok(snapshot)
    }
    fn domain(&self) -> SemanticName {
        "cell.blueprint_library".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == library_document::library_asset_kind()
    }

    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        let definition = crate::behavior::deterministic_initial_behavior::<
            cell_project::ProjectDomainAssetReference,
            BindingId,
        >(asset.into_raw())
        .definition;
        library_document::encode_library(&BlueprintLibraryDocument {
            schema_id: blueprint_definition::BLUEPRINT_LIBRARY_SCHEMA_ID.into(),
            schema_version: blueprint_definition::BLUEPRINT_LIBRARY_SCHEMA_VERSION,
            definition,
            requirements: LibraryRequirements {
                host_kind: LibraryHostKind::Utility,
                bindings: BTreeMap::new(),
            },
        })
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        let document = library_document::decode_library(bytes)?;
        let host = LibraryHost {
            document: None,
            library: &document,
        };
        validate_behavior_parts(&document.definition, &BehaviorSlot::default(), &host)
    }
    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
        let mut schema = behavior_operation_schema();
        schema.domain = self.domain();
        schema.operations.retain(|op| {
            !matches!(
                op.action.operation.as_str(),
                "behavior.remove"
                    | "behavior.resource_bind"
                    | "behavior.local_bind"
                    | "behavior.slot_initial_set"
                    | "behavior.slot_initial_remove"
                    | "behavior.local_reference_create"
                    | "behavior.binding_create"
                    | "behavior.binding_remove"
            )
        });
        schema
            .operations
            .extend(crate::library_authoring::schema().operations);
        Ok(schema)
    }

    fn query_snapshot_with_project(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let document = library_document::decode_library(bytes)?;
        let mut snapshot = self.snapshot(asset, revision, &document)?;
        prune_behavior_snapshot_for_query(&mut snapshot);
        crate::public_interface::enrich_public_interface_query(
            &mut snapshot,
            project.into_raw(),
            asset.into_raw(),
            &document.definition,
        );
        for export in &document.definition.interfaces {
            let reference = member_ref(
                asset.into_raw(),
                document.definition.id,
                "interfaces",
                export.id,
            );
            if let Some(node) = snapshot.nodes.iter_mut().find(|n| n.reference == reference)
                && let Ok(mut signature) = crate::public_interface_signature_with_source(
                    &document.definition,
                    QualifiedInterface {
                        project: project.into_raw(),
                        owner_asset: asset.into_raw(),
                        definition: document.definition.id,
                        export: export.id,
                    },
                    DeclarationSource {
                        project: project.into_raw(),
                        asset: asset.into_raw(),
                        definition: document.definition.id,
                        pinned_revision: None,
                    },
                )
            {
                signature.declaration_source = Some(DeclarationSource {
                    project: project.into_raw(),
                    asset: asset.into_raw(),
                    definition: document.definition.id,
                    pinned_revision: None,
                });
                node.properties.insert(
                    "behavior.public_signature".parse().unwrap(),
                    SemanticProperty {
                        value: crate::public_interface::signature_value(&signature),
                        mutable: false,
                        sensitive: false,
                    },
                );
            }
        }
        if let Some(root) = snapshot
            .nodes
            .iter_mut()
            .find(|n| n.reference == definition_ref(asset.into_raw(), document.definition.id))
        {
            root.properties.insert(
                "behavior.types".parse().unwrap(),
                SemanticProperty {
                    value: crate::public_interface::semantic_json(
                        &serde_json::to_value(&document.definition.types)
                            .map_err(|e| error(e.to_string()))?,
                    ),
                    mutable: false,
                    sensitive: false,
                },
            );
            root.properties.insert(
                "behavior.library_types".parse().unwrap(),
                SemanticProperty {
                    value: crate::public_interface::bounded_readonly_metadata(
                        &document.definition.library_imports,
                    ),
                    mutable: false,
                    sensitive: false,
                },
            );
            root.properties.insert(
                "behavior.import_types".parse().unwrap(),
                SemanticProperty {
                    value: crate::public_interface::readonly_import_type_metadata(
                        &document.definition,
                    ),
                    mutable: false,
                    sensitive: false,
                },
            );
        }
        for binding in &document.definition.bindings {
            if let Some(node) = snapshot.nodes.iter_mut().find(|n| {
                n.reference
                    == member_ref(
                        asset.into_raw(),
                        document.definition.id,
                        "bindings",
                        binding.id,
                    )
            }) {
                node.properties.insert(
                    "behavior.binding_kind".parse().unwrap(),
                    SemanticProperty {
                        value: SemanticValue::Text(
                            if binding.kind == BindingKind::Resource {
                                "resource"
                            } else {
                                "local_target"
                            }
                            .into(),
                        ),
                        mutable: false,
                        sensitive: false,
                    },
                );
                if let Some(requirement) = document.requirements.bindings.get(&binding.id) {
                    let (key, value) = match requirement {
                        BindingRequirement::Local { object_kind } => {
                            ("behavior.object_kind", serde_json::to_value(object_kind))
                        }
                        BindingRequirement::Resource { resource_kind, .. } => (
                            "behavior.resource_kind",
                            serde_json::to_value(resource_kind),
                        ),
                    };
                    node.properties.insert(
                        key.parse().unwrap(),
                        SemanticProperty {
                            value: SemanticValue::Text(value.unwrap().as_str().unwrap().into()),
                            mutable: false,
                            sensitive: false,
                        },
                    );
                }
            }
        }
        prune_behavior_snapshot_for_query(&mut snapshot);
        Ok(snapshot)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        self.apply_action_with_sources(asset, bytes, revision, request, &Default::default())
    }
    fn apply_action_with_sources(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let mut document = library_document::decode_library(bytes)?;
        let before = self.snapshot(asset, revision, &document)?;
        let target = before
            .nodes
            .iter()
            .find(|n| n.reference == request.target)
            .ok_or_else(|| error("Library target stale"))?;
        if !target
            .affordances
            .iter()
            .any(|a| a.operation == request.operation)
        {
            return Err(error("Library action unavailable"));
        }
        let host = LibraryHost {
            document: Some(asset.into_raw()),
            library: &document,
        };
        let mut body = self.view_body(&document);
        if request.operation.as_str() == "behavior.event_handler_ensure"
            && body.definition.main_event_graph.is_none()
            && body.definition.handlers.is_empty()
        {
            let empty: Vec<_> = body
                .definition
                .graphs
                .iter()
                .filter(|graph| {
                    graph.data.nodes.is_empty()
                        && graph.locals.is_empty()
                        && !body
                            .definition
                            .interfaces
                            .iter()
                            .any(|i| i.graph == Some(graph.id))
                })
                .map(|graph| graph.id)
                .collect();
            let main = if empty.len() == 1 {
                empty[0]
            } else {
                let id = cell_id::SystemIdGenerator.generate();
                body.definition.graphs.push(GraphDefinition {
                    id,
                    name: "主事件图".into(),
                    locals: vec![],
                    data: GraphData::default(),
                });
                id
            };
            body.definition.main_event_graph = Some(main);
        }
        let applied = crate::behavior::apply_behavior_request_with_sources(
            asset.into_raw(),
            revision,
            Some(&body),
            request,
            &host,
            descriptors,
        )?;
        document.definition = applied
            .behavior
            .ok_or_else(|| error("Library body cannot be removed by host action"))?
            .definition;
        let after = self.snapshot(
            asset,
            revision
                .checked_add(1)
                .ok_or_else(|| error("revision exhausted"))?,
            &document,
        )?;
        Ok(ProjectDomainApplyResult {
            bytes: library_document::encode_library(&document)?,
            diff: diff_complete_snapshots(&before, &after).map_err(|e| error(e.to_string()))?,
            reverse_diff: diff_complete_snapshots(&after, &before)
                .map_err(|e| error(e.to_string()))?,
        })
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        _: AssetId,
        bytes: &[u8],
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        let document = library_document::decode_library(bytes)?;
        let mut slot: BehaviorSlot<cell_project::ProjectDomainAssetReference, BindingId> =
            Default::default();
        for (id, requirement) in &document.requirements.bindings {
            if let BindingRequirement::Resource {
                default: Some(resource),
                ..
            } = requirement
            {
                slot.resources.insert(*id, resource.clone());
            }
        }
        for import in &document.definition.imports {
            // The cache's concrete endpoint is verified only as source evidence;
            // it is not stored as an instance's runtime binding.
            let reference = import
                .signature
                .declaration_source
                .map(|s| cell_project::ProjectDomainAssetReference {
                    asset: AssetId::from_raw(s.asset),
                    pinned_revision: s.pinned_revision.map(db::AssetRevisionId::from_raw),
                    expected_kind: None,
                })
                .unwrap_or(cell_project::ProjectDomainAssetReference {
                    asset: AssetId::from_raw(import.signature.qualified.owner_asset),
                    pinned_revision: None,
                    expected_kind: None,
                });
            slot.resources.entry(import.binding).or_insert(reference);
        }
        crate::public_interface::validate_interface_imports_template_parts(
            &document.definition,
            &slot,
            descriptors,
            Clone::clone,
        )
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<cell_project::ProjectDomainAssetReference>, ProjectCommandError> {
        let document = library_document::decode_library(bytes)?;
        let mut references =
            crate::public_interface::definition_referenced_assets(&document.definition);
        for requirement in document.requirements.bindings.values() {
            if let BindingRequirement::Resource {
                default: Some(resource),
                ..
            } = requirement
            {
                references.push(resource.clone());
            }
        }
        for import in document
            .definition
            .imports
            .iter()
            .filter(|i| i.signature.declaration_source.is_none())
        {
            references.push(cell_project::ProjectDomainAssetReference {
                asset: AssetId::from_raw(import.signature.qualified.owner_asset),
                pinned_revision: None,
                expected_kind: None,
            });
        }
        Ok(references)
    }
    fn duplicate_document_with_identities(
        &self,
        _source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document = library_document::decode_library(bytes)?;
        let map = BehaviorIdentityMap::for_namespace(destination.into_raw(), &document.definition)
            .map_err(|e| error(e.to_string()))?;
        let body: EmbeddedBehavior<cell_project::ProjectDomainAssetReference, BindingId> =
            EmbeddedBehavior {
                definition: document.definition,
                slot: Default::default(),
            };
        document.definition = map
            .apply(&body)
            .map_err(|e| error(e.to_string()))?
            .definition;
        crate::public_interface::remap_interface_imports(&mut document.definition, identities)?;
        let mut bindings = BTreeMap::new();
        for (id, mut requirement) in document.requirements.bindings {
            if let BindingRequirement::Resource {
                default: Some(resource),
                ..
            } = &mut requirement
            {
                let identity = identities.remap(cell_project::ImportAssetIdentity {
                    asset: resource.asset,
                    revision: resource.pinned_revision,
                })?;
                resource.asset = identity.asset;
                resource.pinned_revision = identity.revision;
            }
            bindings.insert(map.bindings[&id], requirement);
        }
        document.requirements.bindings = bindings;
        library_document::encode_library(&document)
    }
    fn prepare_package_document_with_identities(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(error("Library has no extra blobs"));
        }
        self.duplicate_document_with_identities(source, context.identity.asset, bytes, identities)
    }
}
