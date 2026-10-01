use std::collections::{BTreeMap, BTreeSet};

use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult, ProjectErrorCode,
};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticIdentity, SemanticName, SemanticNode,
    SemanticOrigin, SemanticPath, SemanticProperty, SemanticRef, SemanticRelation,
    SemanticSnapshot, SemanticState, SemanticValue,
};
use db::{AssetId, AssetKind};
use math::Vec2;
use serde::{Deserialize, Serialize};

use crate::{EditorDocument, NodeId, UiNode, WidgetKind};

#[path = "layout_adapter.rs"]
mod layout_adapter;
pub use layout_adapter::LabelFontPatch;
#[path = "attachment_adapter.rs"]
mod attachment_adapter;
#[path = "font_edit_cache.rs"]
mod font_edit_cache;
#[path = "layout_migration.rs"]
mod layout_migration;
#[path = "resource_relations.rs"]
mod resource_relations;
pub use font_edit_cache::FontEditStats;

const UI_DOCUMENT_SCHEMA_VERSION: u32 = 2;

#[derive(Default)]
pub struct UiProjectAdapter {
    main_events: bool,
    event_outputs: bool,
    create_layout: bool,
    create_behavior: bool,
    public_interfaces: bool,
    create_resources: bool,
    font_cache: font_edit_cache::FontEditCache,
}

impl UiProjectAdapter {
    /// Opt in to the event data-output writer barrier; existing documents convert only by command.
    pub fn event_output_authoring() -> Self {
        let mut adapter = Self::main_event_authoring();
        adapter.event_outputs = true;
        adapter
    }

    /// Explicit epoch-12 creation and conversion support; legacy constructors remain compatible.
    pub fn main_event_authoring() -> Self {
        let mut adapter = Self::composition_authoring();
        adapter.main_events = true;
        adapter
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// Opt in for hosts that can edit schema-3 documents. Existing codecs stay unchanged.
    pub fn layout_authoring() -> Self {
        Self {
            create_layout: true,
            ..Self::default()
        }
    }

    /// Explicit schema-4 creation/migration. The schema-3 opt-in remains compatible.
    pub fn behavior_authoring() -> Self {
        Self {
            create_layout: true,
            create_behavior: true,
            ..Self::default()
        }
    }

    pub fn public_interface_authoring() -> Self {
        Self {
            public_interfaces: true,
            ..Self::behavior_authoring()
        }
    }
    /// Explicit resource/attachment schema-5 creation and migration. Legacy opt-ins remain unchanged.
    pub fn composition_authoring() -> Self {
        Self {
            create_resources: true,
            ..Self::public_interface_authoring()
        }
    }
    fn apply_embedded_behavior(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if layout_adapter::is_layout(bytes)? && self.decode_layout(bytes)?.schema_version == 5 {
            return self.apply_ui_attachment(asset, bytes, revision, request, &Default::default());
        }
        cell_project::validate_domain_request(
            &blueprint_editor::behavior::behavior_operation_schema(),
            request,
        )?;
        if !layout_adapter::is_layout(bytes)? {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "embedded UI behavior requires explicit schema-4 migration",
            ));
        }
        let mut document = self.decode_layout(bytes)?;
        if document.schema_version != crate::layout_document::BEHAVIOR_DOCUMENT_SCHEMA_VERSION {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "embedded UI behavior requires explicit schema-4 migration",
            ));
        }
        let before = layout_adapter::snapshot(asset, revision, &document)?;
        let applied = blueprint_editor::behavior::apply_behavior_request(
            asset.into_raw(),
            revision,
            document.behavior.as_ref(),
            request,
            &crate::behavior::UiBehaviorHost {
                asset: Some(asset),
                document: &document,
            },
        )?;
        document.behavior = applied.behavior;
        let output = self.encode_layout(&document)?;
        let after = layout_adapter::snapshot(
            asset,
            revision
                .checked_add(1)
                .ok_or_else(|| invalid("UI author revision exhausted"))?,
            &document,
        )?;
        Ok(ProjectDomainApplyResult {
            bytes: output,
            diff: cell_semantics::diff_complete_snapshots(&before, &after)
                .map_err(adapter_error)?,
            reverse_diff: cell_semantics::diff_complete_snapshots(&after, &before)
                .map_err(adapter_error)?,
        })
    }

    pub fn initial_root(asset: AssetId) -> NodeId {
        cell_id::NamespacedIdGenerator::new(*asset.as_raw()).derive("ui/document/root")
    }

    pub fn encode(&self, document: &EditorDocument) -> Result<Vec<u8>, ProjectCommandError> {
        let nodes = document
            .nodes
            .values()
            .map(|node| StoredUiNode {
                id: node.id,
                kind: node.kind,
                name: node.name.clone(),
                text: node.text.clone(),
                position: [node.position.x, node.position.y],
                size: [node.size.x, node.size.y],
                visible: node.visible,
                children: node.children.clone(),
                attributes: node.attributes.clone(),
            })
            .collect();
        let bytes = serde_json::to_vec_pretty(&StoredUiDocument {
            schema_version: UI_DOCUMENT_SCHEMA_VERSION,
            title: document.title.clone(),
            root: document.root,
            stylesheet: document.stylesheet.clone(),
            nodes,
        })
        .map_err(adapter_error)?;
        if bytes.len() > crate::layout_document::LayoutBudget::default().max_bytes {
            return Err(adapter_failure("encoded legacy UI byte budget exceeded"));
        }
        Ok(bytes)
    }

    pub fn decode(&self, bytes: &[u8]) -> Result<EditorDocument, ProjectCommandError> {
        if bytes.len() > crate::layout_document::LayoutBudget::default().max_bytes {
            return Err(adapter_failure("legacy UI document byte budget exceeded"));
        }
        let stored: StoredUiDocument = serde_json::from_slice(bytes).map_err(adapter_error)?;
        if stored.schema_version != UI_DOCUMENT_SCHEMA_VERSION {
            return Err(adapter_failure(format!(
                "unsupported UI document schema {}",
                stored.schema_version
            )));
        }
        let count = stored.nodes.len();
        if count > crate::layout_document::LayoutBudget::default().max_nodes {
            return Err(adapter_failure("legacy UI node budget exceeded"));
        }
        let nodes = stored
            .nodes
            .into_iter()
            .map(|node| {
                let id = node.id;
                (
                    id,
                    UiNode {
                        id,
                        kind: node.kind,
                        name: node.name,
                        text: node.text,
                        position: Vec2::new(node.position[0], node.position[1]),
                        size: Vec2::new(node.size[0], node.size[1]),
                        visible: node.visible,
                        children: node.children,
                        attributes: node.attributes,
                    },
                )
            })
            .collect::<BTreeMap<_, _>>();
        if nodes.len() != count {
            return Err(adapter_failure("duplicate UI object ID"));
        }
        if !nodes.contains_key(&stored.root) {
            return Err(adapter_failure("UI document root is missing"));
        }
        let document = EditorDocument::from_document_parts(
            stored.title,
            stored.root,
            nodes,
            stored.stylesheet,
        );
        validate_hierarchy(&document)?;
        Ok(document)
    }

    fn snapshot(
        &self,
        asset: AssetId,
        revision: u64,
        document: &EditorDocument,
    ) -> SemanticSnapshot {
        let mut snapshot = SemanticSnapshot::new(name("cell.ui"), revision);
        snapshot.nodes = document
            .nodes
            .values()
            .map(|node| semantic_node(asset, document, node))
            .collect();
        snapshot.canonicalize();
        snapshot
    }
}

impl ProjectDomainAdapter for UiProjectAdapter {
    fn action_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        let current = self.query_source_requirements(asset, bytes, descriptors)?;
        if current != cell_project::ProjectDomainRelationCheck::Complete {
            return Ok(current);
        }
        if layout_adapter::is_layout(bytes)? {
            let doc = self.decode_layout(bytes)?;
            if doc.schema_version == 5 {
                return blueprint_editor::attachment_authoring::requested_attachment_source_requirements(request,descriptors,&crate::behavior::UiBehaviorHost {asset:Some(asset),document:&doc},Clone::clone);
            }
        }
        Ok(cell_project::ProjectDomainRelationCheck::Complete)
    }
    fn query_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        if layout_adapter::is_layout(bytes)? && self.decode_layout(bytes)?.schema_version == 5 {
            resource_relations::validate(self, asset, bytes, descriptors)
        } else {
            // Copy/query must prove legacy Inline imports from the same authorized source context too.
            self.validate_relations(asset, bytes, descriptors)
        }
    }
    fn query_snapshot_with_sources(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let mut snapshot = self.query_snapshot_with_project(project, asset, bytes, revision)?;
        if !layout_adapter::is_layout(bytes)? {
            return Ok(snapshot);
        }
        let doc = self.decode_layout(bytes)?;
        if doc.schema_version != 5 {
            return Ok(snapshot);
        }
        for node in &mut snapshot.nodes {
            if let Ok(id) = reference_widget(&node.reference) {
                if let Some(instance) = doc
                    .nodes
                    .get(&id)
                    .and_then(|n| n.resource_instance.as_ref())
                {
                    node.properties.insert(
                        name("ui.resource_contract"),
                        SemanticProperty {
                            value: resource_relations::instance_contract(
                                self,
                                instance,
                                descriptors,
                            )?,
                            mutable: false,
                            sensitive: false,
                        },
                    );
                }
            }
        }
        if let Some(attachment) = doc.attachment.as_ref().filter(|a| {
            matches!(
                a.source,
                blueprint_definition::BehaviorSource::Shared { .. }
            )
        }) {
            let resolved = blueprint_editor::attachment_resolution::resolve_attachment_definition(
                attachment,
                descriptors,
                Clone::clone,
            )?;
            let mut attached = blueprint_editor::attachment_authoring::shared_attachment_snapshot(
                asset.into_raw(),
                revision,
                doc.attachment.as_ref(),
                Some(
                    blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition {
                        document: resolved.document,
                        definition: &resolved.definition,
                    },
                ),
                &crate::behavior::UiBehaviorHost {
                    asset: Some(asset),
                    document: &doc,
                },
            )?;
            if let Some(requirements) = &resolved.requirements {
                blueprint_editor::attachment_authoring::enrich_attachment_slot_requirements(
                    &mut attached,
                    asset.into_raw(),
                    attachment.slot_id,
                    requirements,
                );
            }
            blueprint_editor::attachment_authoring::enrich_attachment_slot_types(
                &mut attached,
                asset.into_raw(),
                attachment.slot_id,
                &resolved.definition,
            );
            blueprint_editor::behavior::prune_behavior_snapshot_for_query(&mut attached);
            snapshot.nodes.extend(attached.nodes);
            if let Some(declaration) = resolved.declaration_source {
                blueprint_editor::public_interface::enrich_attachment_public_interface_query(
                    &mut snapshot,
                    project.into_raw(),
                    asset.into_raw(),
                    attachment,
                    &resolved.definition,
                    declaration,
                );
            }
            if let Some(root) = snapshot
                .nodes
                .iter_mut()
                .find(|n| n.reference == widget_ref(asset, doc.root))
            {
                root.properties.insert(
                    name("ui.constructor_exports"),
                    SemanticProperty {
                        value: resource_relations::exports_value(
                            project,
                            asset,
                            &resolved.definition,
                            resolved.declaration_source,
                        )?,
                        mutable: false,
                        sensitive: false,
                    },
                );
            }
        }
        bound_ui_query_projections(&mut snapshot)?;
        snapshot.canonicalize();
        Ok(snapshot)
    }
    fn operation_schema(&self) -> Result<cell_project::ProjectDomainSchema, ProjectCommandError> {
        let mut schema = crate::discovery::schema();
        schema.operations.extend(
            blueprint_editor::attachment_authoring::attachment_operation_schema().operations,
        );
        for operation in &mut schema.operations {
            if operation.action.operation.as_str() == "behavior.event_handler_ensure" {
                for parameter in &mut operation.action.parameters {
                    if parameter.name.as_str() == "behavior.host_event" {
                        parameter.schema.allowed = crate::behavior::UI_HOST_EVENTS
                            .iter()
                            .map(|event| SemanticValue::Text((*event).into()))
                            .collect();
                    }
                }
            }
        }
        if !self.create_layout {
            schema.operations.retain(|op| {
                !matches!(
                    op.action.operation.as_str(),
                    "ui.layout_set"
                        | "ui.widget_clone"
                        | "ui.widget_duplicate"
                        | "ui.properties_set"
                        | "ui.widget_replace_content"
                )
            });
        }
        Ok(schema)
    }
    fn query_snapshot_with_project(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let mut snapshot = self.query_snapshot(asset, bytes, revision)?;
        if layout_adapter::is_layout(bytes)? {
            let document = self.decode_layout(bytes)?;
            if let Some(behavior) = &document.behavior {
                blueprint_editor::public_interface::enrich_public_interface_query(
                    &mut snapshot,
                    project.into_raw(),
                    asset.into_raw(),
                    &behavior.definition,
                );
            }
            if let Some(definition) = document
                .attachment
                .as_ref()
                .and_then(|a| a.source.inline_definition())
            {
                blueprint_editor::public_interface::enrich_attachment_public_interface_query(
                    &mut snapshot,
                    project.into_raw(),
                    asset.into_raw(),
                    document.attachment.as_ref().unwrap(),
                    definition,
                    blueprint_definition::DeclarationSource {
                        project: project.into_raw(),
                        asset: asset.into_raw(),
                        definition: definition.id,
                        pinned_revision: None,
                    },
                );
                let exports:Vec<_>=definition.interfaces.iter().filter_map(|e|{
                    let q=blueprint_definition::QualifiedInterface {project:project.into_raw(),owner_asset:asset.into_raw(),definition:definition.id,export:e.id};
                    let mut signature=blueprint_definition::public_interface_signature(definition,q).ok()?;
                    signature.declaration_source=Some(blueprint_definition::DeclarationSource {project:project.into_raw(),asset:asset.into_raw(),definition:definition.id,pinned_revision:None});
                    Some(serde_json::json!({"name":e.name,"reference":blueprint_editor::behavior::member_ref(asset.into_raw(),definition.id,"interfaces",e.id),"signature":signature}))
                }).collect();
                if let Some(root) = snapshot
                    .nodes
                    .iter_mut()
                    .find(|n| n.reference == widget_ref(asset, document.root))
                {
                    root.properties.insert(
                        name("ui.constructor_exports"),
                        SemanticProperty {
                            value: layout_adapter::json_semantic(
                                serde_json::to_value(exports).map_err(adapter_error)?,
                            )?,
                            mutable: false,
                            sensitive: false,
                        },
                    );
                }
            }
        }
        bound_ui_query_projections(&mut snapshot)?;
        Ok(snapshot)
    }
    fn query_snapshot(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        if layout_adapter::is_layout(bytes)? {
            let mut snapshot =
                layout_adapter::snapshot(asset, revision, &self.decode_layout(bytes)?)?;
            blueprint_editor::behavior::prune_behavior_snapshot_for_query(&mut snapshot);
            bound_ui_query_projections(&mut snapshot)?;
            return Ok(snapshot);
        }
        let document = self.decode(bytes)?;
        let mut snapshot = self.snapshot(asset, revision, &document);
        for node in &mut snapshot.nodes {
            let id = reference_widget(&node.reference)?;
            node.affordances = crate::discovery::schema()
                .operations
                .into_iter()
                .filter(|op| match op.action.operation.as_str() {
                    "ui.widget_delete" | "ui.widget_reparent" | "ui.widget_reorder" => {
                        id != document.root
                    }
                    "ui.widget_create" => document.nodes[&id].kind.is_container(),
                    "ui.layout_set"
                    | "ui.widget_clone"
                    | "ui.widget_duplicate"
                    | "ui.properties_set" => false,
                    "ui.widget_replace_content" | "behavior.extract_shared" => false,
                    operation if layout_adapter::is_resource_operation(operation) => false,
                    _ => true,
                })
                .map(|op| op.action)
                .collect();
        }
        Ok(snapshot)
    }

    fn minimum_project_epoch(&self) -> u32 {
        if self.event_outputs {
            return 13;
        }
        if self.main_events {
            return 12;
        }
        if self.create_resources {
            11
        } else if self.public_interfaces {
            10
        } else if self.create_behavior {
            9
        } else {
            3
        }
    }

    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        let value: serde_json::Value = serde_json::from_slice(bytes).map_err(adapter_error)?;
        if value["schema_version"].as_u64() == Some(5) {
            let document = self.decode_layout(bytes)?;
            Ok(document
                .attachment
                .as_ref()
                .and_then(|a| a.inline_definition())
                .map(blueprint_editor::required_behavior_epoch)
                .unwrap_or(11)
                .max(11))
        } else if value["schema_version"].as_u64() == Some(4) {
            let document = self.decode_layout(bytes)?;
            Ok(document
                .behavior
                .as_ref()
                .map(|behavior| blueprint_editor::required_behavior_epoch(&behavior.definition))
                .unwrap_or(8))
        } else {
            Ok(3)
        }
    }

    fn domain(&self) -> SemanticName {
        name("cell.ui")
    }

    fn supports(&self, kind: &AssetKind) -> bool {
        matches!(kind, AssetKind::Custom(value) if value == "ui")
    }

    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        if self.create_layout {
            return self.create_layout_document(asset);
        }
        let root = Self::initial_root(asset);
        self.encode(&EditorDocument::empty_with_root("UI Document", root))
    }

    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if request.operation.as_str().starts_with("behavior.")
            || request.target.kind.as_str().starts_with("blueprint.")
        {
            return self.apply_embedded_behavior(asset, bytes, revision, request);
        }
        cell_project::validate_domain_request(&crate::discovery::schema(), request)?;
        if let Some(result) = self.try_font_edit(asset, bytes, revision, request)? {
            return Ok(result);
        }
        if layout_adapter::is_layout(bytes)? {
            return layout_adapter::apply(self, asset, bytes, revision, request);
        }
        if request.arguments.contains_key(&name("ui.slot"))
            || request.arguments.contains_key(&name("ui.layout_policy"))
            || request.arguments.contains_key(&name("ui.nodes"))
            || request.arguments.contains_key(&name("ui.edits"))
        {
            return Err(invalid(
                "typed layout arguments require explicit schema-3 migration",
            ));
        }
        if request
            .expected_revision
            .is_some_and(|value| value != revision)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                format!(
                    "expected UI revision {:?}, current revision {revision}",
                    request.expected_revision
                ),
            ));
        }
        if request.dry_run {
            return Err(invalid(
                "semantic dry-run must use ProjectCommandRequest.dry_run",
            ));
        }
        let mut document = self.decode(bytes)?;
        validate_reference(asset, &document, &request.target)?;
        let mut values: Vec<_> = request.arguments.values().collect();
        while let Some(value) = values.pop() {
            match value {
                SemanticValue::Reference(reference) => {
                    validate_reference(asset, &document, reference)?
                }
                SemanticValue::List(items) => values.extend(items),
                SemanticValue::Object(items) => values.extend(items.values()),
                _ => {}
            }
        }
        let before = self.snapshot(asset, revision, &document);
        apply_request(&mut document, request)?;
        validate_hierarchy(&document)?;
        let after = self.snapshot(asset, revision + 1, &document);
        Ok(ProjectDomainApplyResult {
            bytes: self.encode(&document)?,
            diff: cell_semantics::diff_complete_snapshots(&before, &after)
                .map_err(adapter_error)?,
            reverse_diff: cell_semantics::diff_complete_snapshots(&after, &before)
                .map_err(adapter_error)?,
        })
    }

    fn apply_action_with_sources(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if (request.operation.as_str().starts_with("behavior.")
            || request.target.kind.as_str().starts_with("blueprint."))
            && layout_adapter::is_layout(bytes)?
            && self.decode_layout(bytes)?.schema_version == 5
        {
            return self.apply_ui_attachment(asset, bytes, revision, request, descriptors);
        }
        self.apply_action(asset, bytes, revision, request)
    }
    fn prepare_extraction(
        &self,
        context: &cell_project::ProjectDomainExtractionContext,
        input: cell_project::ProjectDomainExtractionInput<'_>,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainExtraction, ProjectCommandError> {
        self.extract_ui_attachment(context, input, descriptors)
    }
    fn duplicate_document(
        &self,
        _source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        assets: &BTreeMap<AssetId, AssetId>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if layout_adapter::is_layout(bytes)? {
            return layout_adapter::duplicate_with_identities(
                self,
                destination,
                bytes,
                &cell_project::ProjectDocumentIdentityMap {
                    destination_project: None,
                    assets: assets.clone(),
                    revisions: BTreeMap::new(),
                },
            );
        }
        let document = self.decode(bytes)?;
        let ids = cell_id::NamespacedIdGenerator::new(*destination.as_raw());
        let mapping: BTreeMap<NodeId, NodeId> = document
            .nodes
            .keys()
            .map(|id| (*id, ids.derive(format!("ui/copy/{id}"))))
            .collect();
        let root = mapping[&document.root];
        let nodes = document
            .nodes
            .into_values()
            .map(|mut node| {
                node.id = mapping[&node.id];
                node.children = node.children.iter().map(|id| mapping[id]).collect();
                (node.id, node)
            })
            .collect();
        self.encode(&EditorDocument::from_document_parts(
            document.title,
            root,
            nodes,
            document.stylesheet,
        ))
    }

    fn duplicate_document_with_identities(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if layout_adapter::is_layout(bytes)? {
            return layout_adapter::duplicate_with_identities(self, destination, bytes, identities);
        }
        self.duplicate_document(source, destination, bytes, &identities.assets)
    }
    fn duplicate_document_with_sources(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if layout_adapter::is_layout(bytes)? {
            layout_adapter::duplicate_with_sources(
                self,
                destination,
                bytes,
                identities,
                Some(sources),
            )
        } else {
            self.duplicate_document_with_identities(source, destination, bytes, identities)
        }
    }
    fn prepare_package_document_with_sources(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "UI package rejects auxiliary roles",
            ));
        }
        self.duplicate_document_with_sources(
            source,
            context.identity.asset,
            bytes,
            identities,
            sources,
        )
    }
    fn prepare_package_document_with_identities(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "UI author package does not accept auxiliary blocks",
            ));
        }
        self.duplicate_document_with_identities(source, context.identity.asset, bytes, identities)
    }

    fn migrate_document(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<cell_project::ProjectDomainMigration>, ProjectCommandError> {
        if layout_adapter::is_layout(bytes)? {
            let mut document = self.decode_layout(bytes)?;
            if self.create_resources && document.schema_version < 5 {
                let from_schema = document.schema_version;
                document.schema_version = 5;
                if let Some(behavior) = document.behavior.take() {
                    let slot = cell_id::NamespacedIdGenerator::new(*asset.as_raw()).derive(
                        format!("ui/migration/v5/behavior-slot/{}", behavior.definition.id),
                    );
                    document.attachment = Some(
                        blueprint_definition::BehaviorAttachment::from_inline(slot, behavior),
                    );
                }
                return Ok(Some(cell_project::ProjectDomainMigration {
                    from_schema,
                    to_schema: 5,
                    identity_map: document
                        .nodes
                        .keys()
                        .map(|id| (format!("ui/widget/{id}"), format!("ui/widget/{id}")))
                        .collect(),
                    bytes: self.encode_layout(&document)?,
                }));
            }
            if self.create_behavior && document.schema_version == 3 {
                document.schema_version = crate::layout_document::BEHAVIOR_DOCUMENT_SCHEMA_VERSION;
                return Ok(Some(cell_project::ProjectDomainMigration {
                    from_schema: 3,
                    to_schema: 4,
                    identity_map: document
                        .nodes
                        .keys()
                        .map(|id| (format!("ui/widget/{id}"), format!("ui/widget/{id}")))
                        .collect(),
                    bytes: self.encode_layout(&document)?,
                }));
            }
            return Ok(None);
        }
        let mut value: serde_json::Value = serde_json::from_slice(bytes).map_err(adapter_error)?;
        if value["schema_version"].as_u64() == Some(2) {
            if self.create_layout {
                return layout_migration::migrate(self, asset, bytes).map(Some);
            }
            self.decode(bytes)?;
            return Ok(None);
        }
        if value["schema_version"].as_u64() != Some(1) {
            return Err(adapter_failure("unsupported UI migration source schema"));
        }
        let ids = cell_id::NamespacedIdGenerator::new(*asset.as_raw());
        let mut mapping = BTreeMap::<u64, NodeId>::new();
        for node in value["nodes"]
            .as_array()
            .ok_or_else(|| adapter_failure("legacy UI nodes must be an array"))?
        {
            let old = node["id"]
                .as_u64()
                .ok_or_else(|| adapter_failure("invalid legacy UI node ID"))?;
            if mapping
                .insert(old, ids.derive(format!("ui/migration/v1/node/{old}")))
                .is_some()
            {
                return Err(adapter_failure("duplicate legacy UI node ID"));
            }
        }
        let remap = |value: &serde_json::Value| -> Result<serde_json::Value, ProjectCommandError> {
            let old = value
                .as_u64()
                .ok_or_else(|| adapter_failure("invalid legacy UI reference"))?;
            serde_json::to_value(
                mapping
                    .get(&old)
                    .ok_or_else(|| adapter_failure("missing legacy UI reference"))?,
            )
            .map_err(adapter_error)
        };
        value["root"] = remap(&value["root"])?;
        for node in value["nodes"].as_array_mut().expect("checked nodes") {
            node["id"] = remap(&node["id"])?;
            for child in node["children"]
                .as_array_mut()
                .ok_or_else(|| adapter_failure("invalid legacy UI children"))?
            {
                *child = remap(child)?;
            }
        }
        value["schema_version"] = 2.into();
        let migrated = serde_json::to_vec(&value).map_err(adapter_error)?;
        let document = self.decode(&migrated)?;
        let identity_map = mapping
            .iter()
            .map(|(old, new)| (format!("ui/widget/{old}"), format!("ui/widget/{new}")))
            .collect();
        Ok(Some(cell_project::ProjectDomainMigration {
            from_schema: 1,
            to_schema: 2,
            bytes: self.encode(&document)?,
            identity_map,
        }))
    }

    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        _asset: AssetId,
        bytes: &[u8],
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        if layout_adapter::is_layout(bytes)? && self.decode_layout(bytes)?.schema_version == 5 {
            return resource_relations::validate(self, _asset, bytes, descriptors);
        }
        let references = if layout_adapter::is_layout(bytes)? {
            self.decode_layout(bytes)?
                .behavior
                .as_ref()
                .map(|b| {
                    b.slot
                        .resources
                        .iter()
                        .filter(|(binding, _)| {
                            !b.definition.imports.iter().any(|i| i.binding == **binding)
                        })
                        .map(|(_, r)| r.clone())
                        .collect()
                })
                .unwrap_or_default()
        } else {
            self.referenced_assets(bytes)?
        };
        let mut missing = Vec::new();
        for reference in references {
            if let Some(descriptor) = descriptors.get(reference.asset, reference.pinned_revision) {
                if reference
                    .expected_kind
                    .as_ref()
                    .is_some_and(|kind| *kind != descriptor.kind)
                {
                    return Err(invalid(
                        "UI behavior resource binding has an incompatible asset kind",
                    ));
                }
            } else {
                missing.push(reference);
            }
        }
        if !missing.is_empty() {
            return Ok(cell_project::ProjectDomainRelationCheck::Require(missing));
        }
        if layout_adapter::is_layout(bytes)? {
            if let Some(behavior) = self.decode_layout(bytes)?.behavior {
                return blueprint_editor::public_interface::validate_interface_imports(
                    &behavior,
                    descriptors,
                    Clone::clone,
                );
            }
        }
        Ok(cell_project::ProjectDomainRelationCheck::Complete)
    }

    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<cell_project::ProjectDomainAssetReference>, ProjectCommandError> {
        if !layout_adapter::is_layout(bytes)? {
            return Ok(Vec::new());
        }
        let document = self.decode_layout(bytes)?;
        if document.schema_version == 5 {
            return Ok(resource_relations::references(&document));
        }
        Ok(document
            .behavior
            .as_ref()
            .map(|behavior| behavior.slot.resources.values().cloned().collect())
            .unwrap_or_default())
    }

    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if self.font_cache.validated(bytes) {
            return Ok(());
        }
        if layout_adapter::is_layout(bytes)? {
            return self.decode_layout(bytes).map(|_| ());
        }
        self.decode(bytes).map(|_| ())
    }

    fn validate_commit(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if layout_adapter::is_layout(bytes)? {
            return self.decode_layout(bytes).map(|_| ());
        }
        let document = self.decode(bytes)?;
        eui::UiDocument::parse(&document.to_xml()).map_err(adapter_error)?;
        eui::StyleSheet::parse(&document.stylesheet).map_err(adapter_error)?;
        Ok(())
    }
}
fn bound_ui_query_projections(snapshot: &mut SemanticSnapshot) -> Result<(), ProjectCommandError> {
    for node in &mut snapshot.nodes {
        for (key, property) in &mut node.properties {
            if matches!(
                key.as_str(),
                "behavior.attachment_record"
                    | "ui.attachment"
                    | "ui.resource_instance"
                    | "ui.resource_contract"
                    | "ui.constructor_exports"
            ) {
                let size = serde_json::to_vec(&property.value)
                    .map_err(adapter_error)?
                    .len();
                if size > 16 * 1024 {
                    property.value = SemanticValue::Object(BTreeMap::from([
                        (name("ui.omitted"), SemanticValue::Bool(true)),
                        (name("ui.bytes"), SemanticValue::Integer(size as i64)),
                    ]));
                    property.mutable = false;
                }
            }
        }
    }
    Ok(())
}

fn apply_request(
    document: &mut EditorDocument,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    match request.operation.as_str() {
        "ui.widget_create" => {
            let parent = target_widget(request)?;
            let kind = parse_kind(argument_text(request, "ui.widget_kind")?)?;
            let id = document.add_node(parent, kind).map_err(invalid)?;
            if let Some(SemanticValue::Text(name)) = request.arguments.get(&name("ui.name")) {
                document.node_mut(id).expect("new widget exists").name = name.clone();
            }
        }
        "ui.widget_delete" => {
            let target = target_widget(request)?;
            if !document.remove_node(target) {
                return Err(invalid("root or missing widget cannot be deleted"));
            }
        }
        "ui.widget_reparent" => {
            let target = target_widget(request)?;
            let parent = reference_widget(argument_reference(request, "ui.parent")?)?;
            let index = argument_integer(request, "ui.index")?.max(0) as usize;
            if !document.reparent(target, parent, index) {
                return Err(invalid("UI reparent operation is invalid"));
            }
        }
        "ui.widget_reorder" => {
            let target = target_widget(request)?;
            let parent = document
                .parent_of(target)
                .ok_or_else(|| invalid("root widget cannot be reordered"))?;
            let current = document.nodes[&parent]
                .children
                .iter()
                .position(|child| *child == target)
                .expect("parent contains target");
            let target_index = argument_integer(request, "ui.index")?.max(0) as usize;
            let direction = target_index as isize - current as isize;
            if direction != 0 && !document.move_sibling(target, direction) {
                return Err(invalid("UI reorder operation is invalid"));
            }
        }
        "ui.property_set" => {
            let target = target_widget(request)?;
            let property = argument_text(request, "ui.property_name")?;
            let value = argument(request, "ui.property_value")?;
            let node = document
                .node_mut(target)
                .ok_or_else(|| invalid("UI widget does not exist"))?;
            set_property(node, property, value)?;
        }
        "ui.binding_set" => {
            let target = target_widget(request)?;
            let property = argument_text(request, "ui.binding_property")?;
            let path = argument_text(request, "ui.binding_path")?;
            let node = document
                .node_mut(target)
                .ok_or_else(|| invalid("UI widget does not exist"))?;
            node.attributes.insert("bind".into(), path.into());
            node.attributes
                .insert("bind-property".into(), property.into());
        }
        operation => return Err(invalid(format!("unsupported UI operation {operation}"))),
    }
    Ok(())
}

fn set_property(
    node: &mut UiNode,
    property: &str,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    match property {
        "name" => node.name = text(value)?.into(),
        "text" => node.text = text(value)?.into(),
        "visible" => node.visible = boolean(value)?,
        "x" => node.position.x = number(value)? as f32,
        "y" => node.position.y = number(value)? as f32,
        "width" => node.size.x = number(value)? as f32,
        "height" => node.size.y = number(value)? as f32,
        property if property.starts_with("attribute.") => {
            if property[10..].trim().eq_ignore_ascii_case("style") {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "attribute.style is reserved; discover ui.allowed_properties individual typed style fields",
                ));
            }

            node.attributes.insert(
                property.trim_start_matches("attribute.").into(),
                text(value)?.into(),
            );
        }
        _ => return Err(invalid(format!("unsupported UI property {property}"))),
    }
    Ok(())
}

fn semantic_node(asset: AssetId, document: &EditorDocument, node: &UiNode) -> SemanticNode {
    let reference = widget_ref(asset, node.id);
    let relations = document.parent_of(node.id).map_or_else(Vec::new, |parent| {
        vec![SemanticRelation {
            kind: name("semantic.contained_by"),
            source: reference.clone(),
            target: widget_ref(asset, parent),
            label: None,
        }]
    });
    let mut properties = BTreeMap::from([
        property("ui.name", SemanticValue::Text(node.name.clone())),
        property("ui.text", SemanticValue::Text(node.text.clone())),
        property("ui.visible", SemanticValue::Bool(node.visible)),
        property("ui.x", SemanticValue::Number(f64::from(node.position.x))),
        property("ui.y", SemanticValue::Number(f64::from(node.position.y))),
        property("ui.width", SemanticValue::Number(f64::from(node.size.x))),
        property("ui.height", SemanticValue::Number(f64::from(node.size.y))),
        property(
            "ui.children",
            SemanticValue::List(
                node.children
                    .iter()
                    .map(|id| SemanticValue::Reference(Box::new(widget_ref(asset, *id))))
                    .collect(),
            ),
        ),
        property(
            "ui.attributes",
            SemanticValue::List(
                node.attributes
                    .iter()
                    .map(|(key, value)| {
                        SemanticValue::List(vec![
                            SemanticValue::Text(key.clone()),
                            SemanticValue::Text(value.clone()),
                        ])
                    })
                    .collect(),
            ),
        ),
    ]);
    let (_, mut capabilities) = property(
        "ui.allowed_properties",
        layout_adapter::json_semantic(crate::property_discovery::allowed_properties(
            &eui::WidgetFactoryRegistry::default(),
            node.kind.tag(),
        ))
        .expect("static author property contract"),
    );
    capabilities.mutable = false;
    properties.insert(name("ui.allowed_properties"), capabilities);
    if node.id == document.root {
        properties.extend([
            property(
                "ui.document_title",
                SemanticValue::Text(document.title.clone()),
            ),
            property(
                "ui.stylesheet",
                SemanticValue::Text(document.stylesheet.clone()),
            ),
        ]);
    }
    if node.id == document.root {
        if let Some(p) = properties.get_mut(&name("ui.stylesheet")) {
            p.mutable = false;
        }
    }
    SemanticNode {
        reference,
        kind: name(&format!("ui.widget.{}", kind_name(node.kind))),
        label: node.name.clone(),
        description: Some(node.kind.tag().into()),
        state: SemanticState {
            enabled: node.visible,
            ..SemanticState::default()
        },
        properties,
        relations,
        affordances: Vec::new(),
        origin: Some(SemanticOrigin {
            source_kind: name("ui.editor_widget"),
            document: Some(asset.into_raw()),
            path: Some(format!("ui/widget/{}", node.id)),
            span: None,
        }),
    }
}

fn validate_hierarchy(document: &EditorDocument) -> Result<(), ProjectCommandError> {
    let mut seen = BTreeSet::new();
    let mut stack = vec![(document.root, 0usize)];
    while let Some((id, depth)) = stack.pop() {
        if depth > crate::layout_document::LayoutBudget::default().max_depth {
            return Err(adapter_failure("legacy UI depth budget exceeded"));
        }
        if !seen.insert(id) {
            return Err(adapter_failure(
                "UI hierarchy contains a cycle or duplicate child",
            ));
        }
        let node = document
            .node(id)
            .ok_or_else(|| adapter_failure(format!("UI hierarchy is missing node {id}")))?;
        stack.extend(node.children.iter().map(|id| (*id, depth + 1)));
    }
    if seen.len() != document.nodes.len() {
        return Err(adapter_failure("UI document contains unreachable nodes"));
    }
    Ok(())
}

fn target_widget(request: &SemanticActionRequest) -> Result<NodeId, ProjectCommandError> {
    reference_widget(&request.target)
}

fn validate_reference(
    asset: AssetId,
    document: &EditorDocument,
    reference: &SemanticRef,
) -> Result<(), ProjectCommandError> {
    let id = reference_widget(reference)?;
    if *reference != widget_ref(asset, id) || document.node(id).is_none() {
        return Err(invalid(
            "UI reference must identify an existing widget in the current document",
        ));
    }
    Ok(())
}

pub(crate) fn reference_widget(reference: &SemanticRef) -> Result<NodeId, ProjectCommandError> {
    let SemanticIdentity::DocumentPath { path, .. } = &reference.identity else {
        return Err(invalid("UI target must use a document path"));
    };
    path.as_str()
        .strip_prefix("ui/widget/")
        .ok_or_else(|| invalid("target is not a UI widget"))?
        .parse::<NodeId>()
        .map_err(|_| invalid("invalid UI widget ID"))
}

/// Complete canonical reference to an author Widget in its owning resource.
pub fn widget_ref(asset: AssetId, id: NodeId) -> SemanticRef {
    SemanticRef::document_path(
        name("ui.widget"),
        asset.into_raw(),
        SemanticPath::new(format!("ui/widget/{}", id)).expect("UI widget path is valid"),
    )
}

fn argument<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a SemanticValue, ProjectCommandError> {
    request
        .arguments
        .get(&name(key))
        .ok_or_else(|| invalid(format!("missing argument {key}")))
}

fn argument_text<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a str, ProjectCommandError> {
    text(argument(request, key)?)
}

fn argument_integer(
    request: &SemanticActionRequest,
    key: &str,
) -> Result<i64, ProjectCommandError> {
    match argument(request, key)? {
        SemanticValue::Integer(value) => Ok(*value),
        _ => Err(invalid(format!("argument {key} must be an integer"))),
    }
}

fn argument_reference<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a SemanticRef, ProjectCommandError> {
    match argument(request, key)? {
        SemanticValue::Reference(reference) => Ok(reference),
        _ => Err(invalid(format!("argument {key} must be a reference"))),
    }
}

fn text(value: &SemanticValue) -> Result<&str, ProjectCommandError> {
    match value {
        SemanticValue::Text(value) => Ok(value),
        _ => Err(invalid("value must be text")),
    }
}

fn boolean(value: &SemanticValue) -> Result<bool, ProjectCommandError> {
    match value {
        SemanticValue::Bool(value) => Ok(*value),
        _ => Err(invalid("value must be boolean")),
    }
}

fn number(value: &SemanticValue) -> Result<f64, ProjectCommandError> {
    match value {
        SemanticValue::Number(value) => Ok(*value),
        SemanticValue::Integer(value) => Ok(*value as f64),
        _ => Err(invalid("value must be numeric")),
    }
}

fn parse_kind(value: &str) -> Result<WidgetKind, ProjectCommandError> {
    match value {
        "canvas" => Ok(WidgetKind::Canvas),
        "panel" => Ok(WidgetKind::Panel),
        "vbox" => Ok(WidgetKind::VBox),
        "hbox" => Ok(WidgetKind::HBox),
        "label" => Ok(WidgetKind::Label),
        "button" => Ok(WidgetKind::Button),
        "text_input" => Ok(WidgetKind::TextInput),
        "slider" => Ok(WidgetKind::Slider),
        _ => Err(invalid(format!("unknown UI widget kind {value}"))),
    }
}

fn kind_name(kind: WidgetKind) -> &'static str {
    match kind {
        WidgetKind::Canvas => "canvas",
        WidgetKind::Panel => "panel",
        WidgetKind::VBox => "vbox",
        WidgetKind::HBox => "hbox",
        WidgetKind::Label => "label",
        WidgetKind::Button => "button",
        WidgetKind::TextInput => "text_input",
        WidgetKind::Slider => "slider",
    }
}

fn property(name_value: &str, value: SemanticValue) -> (SemanticName, SemanticProperty) {
    (
        name(name_value),
        SemanticProperty {
            value,
            mutable: true,
            sensitive: false,
        },
    )
}

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("built-in UI semantic name is valid")
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

fn adapter_failure(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::AdapterFailure, message)
}

fn adapter_error(error: impl std::fmt::Display) -> ProjectCommandError {
    adapter_failure(error.to_string())
}

#[derive(Serialize, Deserialize)]
struct StoredUiDocument {
    schema_version: u32,
    title: String,
    root: NodeId,
    stylesheet: String,
    nodes: Vec<StoredUiNode>,
}

#[derive(Serialize, Deserialize)]
struct StoredUiNode {
    id: NodeId,
    kind: WidgetKind,
    name: String,
    text: String,
    position: [f32; 2],
    size: [f32; 2],
    visible: bool,
    children: Vec<NodeId>,
    #[serde(deserialize_with = "unique_legacy_attributes")]
    attributes: BTreeMap<String, String>,
}

fn unique_legacy_attributes<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, String>, D::Error> {
    struct Unique;
    impl<'de> serde::de::Visitor<'de> for Unique {
        type Value = BTreeMap<String, String>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("unique legacy attribute names")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut result = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, String>()? {
                if result.insert(key, value).is_some() {
                    return Err(serde::de::Error::custom("duplicate legacy attribute"));
                }
            }
            Ok(result)
        }
    }
    deserializer.deserialize_map(Unique)
}

#[cfg(test)]
mod contract_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    fn request(
        ids: &mut SequenceIdGenerator,
        target: SemanticRef,
        operation: &str,
        arguments: Vec<(&str, SemanticValue)>,
    ) -> SemanticActionRequest {
        SemanticActionRequest {
            request_id: ids.generate(),
            target,
            operation: name(operation),
            arguments: arguments.into_iter().map(|(k, v)| (name(k), v)).collect(),
            expected_revision: Some(0),
            dry_run: false,
        }
    }
    #[test]
    fn actions_reject_foreign_documents_and_wrong_kinds() {
        let mut ids = SequenceIdGenerator::new(100);
        let asset = ids.generate();
        let foreign = ids.generate();
        let adapter = UiProjectAdapter::new();
        let document = EditorDocument::empty("test");
        let bytes = adapter.encode(&document).unwrap();
        let mut action = request(
            &mut ids,
            widget_ref(foreign, document.root),
            "ui.property_set",
            vec![
                ("ui.property_name", SemanticValue::Text("text".into())),
                ("ui.property_value", SemanticValue::Text("changed".into())),
            ],
        );
        assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
        action.target = widget_ref(asset, document.root);
        action.target.kind = name("scene.entity");
        assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
        assert_eq!(adapter.encode(&document).unwrap(), bytes);
    }
    #[test]
    fn legacy_delete_rejects_batch_arguments_instead_of_deleting_only_one_node() {
        let mut ids = SequenceIdGenerator::new(99);
        let asset = ids.generate();
        let adapter = UiProjectAdapter::new();
        let mut document = EditorDocument::empty("legacy");
        let a = document
            .add_node(document.root, WidgetKind::Button)
            .unwrap();
        let b = document
            .add_node(document.root, WidgetKind::Button)
            .unwrap();
        let bytes = adapter.encode(&document).unwrap();
        let action = request(
            &mut ids,
            widget_ref(asset, a),
            "ui.widget_delete",
            vec![(
                "ui.nodes",
                SemanticValue::List(vec![
                    SemanticValue::Reference(Box::new(widget_ref(asset, a))),
                    SemanticValue::Reference(Box::new(widget_ref(asset, b))),
                ]),
            )],
        );
        assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
        assert_eq!(adapter.encode(&document).unwrap(), bytes);
    }

    #[test]
    fn absolute_reorder_and_arbitrary_attribute_keys_have_diffs() {
        let mut ids = SequenceIdGenerator::new(100);
        let asset = ids.generate();
        let adapter = UiProjectAdapter::new();
        let mut document = EditorDocument::empty("test");
        let a = document
            .add_node(document.root, WidgetKind::Button)
            .unwrap();
        let b = document
            .add_node(document.root, WidgetKind::Button)
            .unwrap();
        let c = document
            .add_node(document.root, WidgetKind::Button)
            .unwrap();
        document
            .node_mut(a)
            .unwrap()
            .attributes
            .insert("x-y".into(), "one".into());
        document
            .node_mut(a)
            .unwrap()
            .attributes
            .insert("x_y".into(), "two".into());
        let bytes = adapter.encode(&document).unwrap();
        let action = request(
            &mut ids,
            widget_ref(asset, a),
            "ui.widget_reorder",
            vec![("ui.index", SemanticValue::Integer(2))],
        );
        let applied = adapter.apply_action(asset, &bytes, 0, &action).unwrap();
        assert_eq!(
            adapter
                .decode(&applied.bytes)
                .unwrap()
                .node(document.root)
                .unwrap()
                .children,
            vec![b, c, a]
        );
        assert!(!applied.diff.changes.is_empty());
        assert!(!applied.reverse_diff.changes.is_empty());
        let action = request(
            &mut ids,
            widget_ref(asset, a),
            "ui.property_set",
            vec![
                (
                    "ui.property_name",
                    SemanticValue::Text("attribute.x-y".into()),
                ),
                ("ui.property_value", SemanticValue::Text("changed".into())),
            ],
        );
        assert!(
            !adapter
                .apply_action(asset, &bytes, 0, &action)
                .unwrap()
                .diff
                .changes
                .is_empty()
        );
    }
}
