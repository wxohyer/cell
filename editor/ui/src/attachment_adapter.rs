//! Attached behavior author requests share the Project writer and exact source resolver.
use super::*;
use blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition;
impl UiProjectAdapter {
    pub(super) fn apply_ui_attachment(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let mut document = self.decode_layout(bytes)?;
        let source = if let Some(a) = document
            .attachment
            .as_ref()
            .filter(|a| a.inline_definition().is_none())
        {
            Some(
                blueprint_editor::attachment_resolution::resolve_attachment_definition(
                    a,
                    descriptors,
                    Clone::clone,
                )?,
            )
        } else {
            None
        };
        let resolved = source.as_ref().map(|s| ResolvedAttachmentDefinition {
            document: s.document,
            definition: &s.definition,
        });
        let before =
            layout_adapter::snapshot_with_attachment_source(asset, revision, &document, resolved)?;
        let applied =
            blueprint_editor::attachment_authoring::apply_attachment_request_with_sources_mode(
                asset.into_raw(),
                revision,
                document.attachment.as_ref(),
                request,
                descriptors,
                &crate::behavior::UiBehaviorHost {
                    asset: Some(asset),
                    document: &document,
                },
                Clone::clone,
                self.main_events,
            )?;
        document.attachment = applied.attachment;
        let output = self.encode_layout(&document)?;
        let new_source = if let Some(a) = document
            .attachment
            .as_ref()
            .filter(|a| a.inline_definition().is_none())
        {
            Some(
                blueprint_editor::attachment_resolution::resolve_attachment_definition(
                    a,
                    descriptors,
                    Clone::clone,
                )?,
            )
        } else {
            None
        };
        let new_resolved = new_source.as_ref().map(|s| ResolvedAttachmentDefinition {
            document: s.document,
            definition: &s.definition,
        });
        let after = layout_adapter::snapshot_with_attachment_source(
            asset,
            revision
                .checked_add(1)
                .ok_or_else(|| invalid("UI revision exhausted"))?,
            &document,
            new_resolved,
        )?;
        Ok(ProjectDomainApplyResult {
            bytes: output,
            diff: cell_semantics::diff_complete_snapshots(&before, &after)
                .map_err(adapter_error)?,
            reverse_diff: cell_semantics::diff_complete_snapshots(&after, &before)
                .map_err(adapter_error)?,
        })
    }
    pub(super) fn extract_ui_attachment(
        &self,
        context: &cell_project::ProjectDomainExtractionContext,
        input: cell_project::ProjectDomainExtractionInput<'_>,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainExtraction, ProjectCommandError> {
        let mut document = self.decode_layout(input.current)?;
        if document.schema_version != 5 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "shared UI extraction requires explicit schema-5 migration",
            ));
        }
        let attachment = document
            .attachment
            .as_ref()
            .ok_or_else(|| invalid("UI has no inline behavior to extract"))?;
        if input.request.operation.as_str() != "behavior.extract_shared"
            || input.request.target
                != blueprint_editor::attachment_authoring::attachment_ref(
                    context.owner.into_raw(),
                    attachment.slot_id,
                )
            || input.request.expected_revision != Some(context.expected_owner_revision)
            || input.request.dry_run
            || !input.request.arguments.is_empty()
        {
            return Err(invalid(
                "extraction requires current full attachment reference, expected revision and no arbitrary body arguments",
            ));
        }
        let definition = attachment
            .inline_definition()
            .ok_or_else(|| invalid("only an inline UI definition can be extracted"))?;
        let mut bindings = BTreeMap::new();
        for binding in &definition.bindings {
            let requirement = match binding.kind {
                blueprint_definition::BindingKind::LocalTarget => {
                    blueprint_definition::BindingRequirement::Local {
                        object_kind: blueprint_definition::ObjectKind::UiWidget,
                    }
                }
                blueprint_definition::BindingKind::Resource => {
                    let reference=attachment.slot.resources.get(&binding.id).ok_or_else(||invalid("bind each resource to a typed source before extracting its resource-kind requirement"))?;
                    let actual = if let Some(pin) = reference.pinned_revision {
                        descriptors.get(reference.asset, Some(pin)).map(|d| &d.kind)
                    } else {
                        descriptors.get_author(reference.asset).map(|d| &d.kind)
                    };
                    let kind =
                        reference.expected_kind.as_ref().or(actual).ok_or_else(|| {
                            invalid("resource requirement source kind is unresolved")
                        })?;
                    blueprint_definition::BindingRequirement::Resource {
                        resource_kind: resource_kind(kind)?,
                        default: None,
                    }
                }
            };
            bindings.insert(binding.id, requirement);
        }
        let reference = cell_project::ProjectDomainAssetReference {
            asset: context.new_asset,
            expected_kind: Some(blueprint_editor::library_document::library_asset_kind()),
            pinned_revision: context.pin_new_reference.then_some(context.new_revision),
        };
        let extracted = blueprint_definition::extract_inline_attachment(
            attachment,
            reference.clone(),
            blueprint_definition::LibraryRequirements::<cell_project::ProjectDomainAssetReference> {
                host_kind: blueprint_definition::LibraryHostKind::Ui,
                bindings,
            },
        )
        .map_err(adapter_error)?;
        let before =
            layout_adapter::snapshot(context.owner, context.expected_owner_revision, &document)?;
        let definition = extracted.library.definition.clone();
        document.attachment = Some(extracted.owner);
        let owner_current = self.encode_layout(&document)?;
        let after = layout_adapter::snapshot_with_attachment_source(
            context.owner,
            context
                .expected_owner_revision
                .checked_add(1)
                .ok_or_else(|| invalid("UI revision exhausted"))?,
            &document,
            Some(ResolvedAttachmentDefinition {
                document: context.new_asset.into_raw(),
                definition: &definition,
            }),
        )?;
        let library = blueprint_editor::library_document::encode_library(&extracted.library)?;
        let mut semantic_mapping = BTreeMap::new();
        for node in &before.nodes {
            if let SemanticIdentity::DocumentPath {
                document: owner,
                path,
            } = &node.reference.identity
            {
                if *owner == context.owner.into_raw()
                    && node.reference.kind.as_str().starts_with("blueprint.")
                {
                    semantic_mapping.insert(
                        node.reference.clone(),
                        SemanticRef::document_path(
                            node.reference.kind.clone(),
                            context.new_asset.into_raw(),
                            path.clone(),
                        ),
                    );
                }
            }
        }
        Ok(cell_project::ProjectDomainExtraction {
            owner_current,
            owner_saved: input.saved.map(ToOwned::to_owned),
            owner_diff: cell_semantics::diff_complete_snapshots(&before, &after)
                .map_err(adapter_error)?,
            owner_reverse_diff: cell_semantics::diff_complete_snapshots(&after, &before)
                .map_err(adapter_error)?,
            artifact: cell_project::ProjectDomainArtifact {
                asset: context.new_asset,
                kind: blueprint_editor::library_document::library_asset_kind(),
                domain: "cell.blueprint_library".into(),
                current: library.clone(),
                saved: Some(library),
            },
            references: vec![reference],
            semantic_mapping,
        })
    }
}
fn resource_kind(
    kind: &AssetKind,
) -> Result<blueprint_definition::ResourceKind, ProjectCommandError> {
    use blueprint_definition::ResourceKind as R;
    Ok(match kind {
        AssetKind::Blueprint => R::Blueprint,
        AssetKind::Scene => R::Scene,
        AssetKind::Prefab => R::Prefab,
        AssetKind::Model => R::Model,
        AssetKind::Material => R::Material,
        AssetKind::Texture => R::Texture,
        AssetKind::Animation => R::Animation,
        AssetKind::Custom(s) if s == "ui" => R::Ui,
        AssetKind::Custom(s) if s == "blueprint_library" => R::BlueprintLibrary,
        AssetKind::Custom(s) if s == "cell.effect" => R::Effect,
        AssetKind::Custom(s) if s == "gaussian-splat" => R::Gaussian,
        _ => {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "resource kind has no shared blueprint contract",
            ));
        }
    })
}
