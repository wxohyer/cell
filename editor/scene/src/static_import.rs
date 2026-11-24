//! Host-driven conversion through trusted project staging. No source bytes enter Undo.
use std::collections::{BTreeMap, BTreeSet};

use crate::import_sink::{ProjectBlobSink, sink_error, staged_blocks};
use cell_3d::{
    asset::{BlobSpan, DataBlock, ResourceDraftData},
    import_record::*,
    provenance::{ImportBudget as ReportBudget, SourceIdentity},
};
use cell_3d_tools::{
    BlobSink, ImportControl, ImportDraft, ImportError, ImportOptions, SourceResolver,
};
use cell_id::IdGenerator;
use cell_project::{
    CandidateAssetKey, ImportAssetTarget, ImportBudget, ImportCandidateAsset, ImportCandidateGraph,
    ImportRun, ProjectEntryRef, ProjectPreparedCommand, ProjectRevision, ProjectSessionCommandPort,
};
use cell_storage::OperationContext;
use db::{AssetKind, AssetPath, BlobId};

/// The host keeps this handle while polling conversion. On abandoned work, call `cancel`;
/// reopening expires handles but conservatively retains source manifests/CAS objects.
/// Dropping a future never publishes assets. Keep the job until apply succeeds or cancel it.
pub struct StaticGltfImport {
    run: ImportRun,
    revision: ProjectRevision,
    options: ImportOptions,
    context: OperationContext,
    animated: bool,
}
impl StaticGltfImport {
    pub async fn begin<P: ProjectSessionCommandPort + ?Sized>(
        port: &P,
        options: ImportOptions,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> Result<Self, ImportError> {
        Self::begin_profile(port, options, revision, context, false).await
    }

    /// Begin an animated node-TRS import through the same staged ProjectSession protocol.
    pub async fn begin_animated<P: ProjectSessionCommandPort + ?Sized>(
        port: &P,
        options: ImportOptions,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> Result<Self, ImportError> {
        Self::begin_profile(port, options, revision, context, true).await
    }

    async fn begin_profile<P: ProjectSessionCommandPort + ?Sized>(
        port: &P,
        mut options: ImportOptions,
        revision: ProjectRevision,
        context: OperationContext,
        animated: bool,
    ) -> Result<Self, ImportError> {
        // The project graph also contains its retained ImportRecord.
        options.limits.max_assets = options
            .limits
            .max_assets
            .min(cell_project::IMPORT_GRAPH_ASSETS - 1);
        let limits = &options.limits;
        let chunks = u32::try_from(limits.max_output_blocks)
            .map_err(|_| ImportError::Budget("staging chunks"))?;
        let budget = ImportBudget {
            chunk_bytes: limits.block_bytes as u64,
            total_bytes: limits.max_output_bytes,
            chunks,
        };
        let run = port
            .begin_import(budget, revision, context.clone())
            .await
            .map_err(sink_error)?;
        Ok(Self {
            run,
            revision,
            options,
            context,
            animated,
        })
    }
    pub async fn cancel<P: ProjectSessionCommandPort + ?Sized>(
        &self,
        port: &P,
    ) -> Result<(), ImportError> {
        // Cleanup must remain possible after the conversion's token has been cancelled.
        port.cancel_import(&self.run, OperationContext::default())
            .await
            .map_err(sink_error)
    }
    pub(crate) async fn prepare_retained<
        P: ProjectSessionCommandPort + ?Sized,
        R: SourceResolver,
        G: IdGenerator,
    >(
        &self,
        port: &P,
        root: &[u8],
        resolver: &mut R,
        ids: &mut G,
        destination: ProjectEntryRef,
    ) -> Result<ProjectPreparedCommand, ImportError> {
        self.prepare_inner(port, root, resolver, ids, destination)
            .await
    }

    pub async fn prepare<
        P: ProjectSessionCommandPort + ?Sized,
        R: SourceResolver,
        G: IdGenerator,
    >(
        &self,
        port: &P,
        root: &[u8],
        resolver: &mut R,
        ids: &mut G,
        destination: ProjectEntryRef,
    ) -> Result<ProjectPreparedCommand, ImportError> {
        let result = self
            .prepare_inner(port, root, resolver, ids, destination)
            .await;
        match result {
            Ok(prepared) => Ok(prepared),
            Err(error) => {
                if let Err(cleanup) = self.cancel(port).await {
                    return Err(ImportError::Sink(format!(
                        "{error}; staging cleanup failed: {cleanup}"
                    )));
                }
                Err(error)
            }
        }
    }
    async fn prepare_inner<
        P: ProjectSessionCommandPort + ?Sized,
        R: SourceResolver,
        G: IdGenerator,
    >(
        &self,
        port: &P,
        root: &[u8],
        resolver: &mut R,
        ids: &mut G,
        destination: ProjectEntryRef,
    ) -> Result<ProjectPreparedCommand, ImportError> {
        let mut sink = ProjectBlobSink::new(port, &self.run, &self.context);
        let draft = convert_gltf(
            root,
            &self.options,
            resolver,
            &mut sink,
            ids,
            &self.context,
            self.animated,
        )
        .await?;
        if draft.statistics.output_bytes != sink.bytes
            || draft.statistics.output_blobs != sink.chunks
            || draft.statistics.output_assets != draft.assets.len() as u64 + 1
        {
            return Err(ImportError::Invalid(
                "converter output statistics do not match staged results".into(),
            ));
        }
        let assets = gltf_candidates(draft, &self.options)?
            .into_iter()
            .map(|candidate| {
                Ok(ImportCandidateAsset {
                    key: candidate.key,
                    kind: candidate.kind,
                    path: candidate.path,
                    display_name: candidate.display_name,
                    tags: BTreeSet::new(),
                    document: candidate.document,
                    blobs: staged_blocks(&candidate.blocks, &sink.blobs)?,
                    bindings: candidate.bindings,
                })
            })
            .collect::<Result<_, ImportError>>()?;
        let graph = ImportCandidateGraph {
            assets,
            ..Default::default()
        };
        let seal = port
            .seal_import(&self.run, self.context.clone())
            .await
            .map_err(sink_error)?;
        port.prepare_import_graph(
            seal,
            graph,
            destination,
            format!("Import {}", source_label(&self.options.source_name)),
            self.revision,
            self.context.clone(),
        )
        .await
        .map_err(sink_error)
    }
}
pub(crate) async fn convert_gltf(
    root: &[u8],
    options: &ImportOptions,
    resolver: &mut impl SourceResolver,
    sink: &mut impl BlobSink,
    ids: &mut impl IdGenerator,
    context: &OperationContext,
    animated: bool,
) -> Result<ImportDraft, ImportError> {
    let cancelled = || context.cancellation.is_cancelled();
    let control = ImportControl::new(&cancelled);
    let draft = if animated {
        cell_3d_tools::import_animated_gltf(root, options, resolver, sink, ids, &control).await?
    } else {
        cell_3d_tools::import_static_gltf(root, options, resolver, sink, ids, &control).await?
    };
    control.check()?;
    Ok(draft)
}

fn invalid(message: &str) -> ImportError {
    ImportError::Invalid(message.into())
}
fn source_label(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    let mut end = name.len().min(256);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}
pub(crate) struct GltfCandidate {
    pub(crate) key: CandidateAssetKey,
    pub(crate) kind: AssetKind,
    pub(crate) path: AssetPath,
    pub(crate) display_name: String,
    pub(crate) document: Vec<u8>,
    pub(crate) blocks: Vec<DataBlock>,
    pub(crate) bindings: BTreeMap<String, ImportAssetTarget>,
}

pub(crate) fn gltf_candidates(
    draft: ImportDraft,
    options: &ImportOptions,
) -> Result<Vec<GltfCandidate>, ImportError> {
    let mapped: BTreeMap<_, _> = draft
        .mappings
        .iter()
        .map(|mapping| (&mapping.source, &mapping.target))
        .collect();
    let outcomes: BTreeMap<_, _> = draft
        .outcomes
        .iter()
        .filter_map(|outcome| {
            outcome
                .target
                .as_ref()
                .map(|target| (&outcome.source, target))
        })
        .collect();
    if mapped.len() != draft.mappings.len() || mapped != outcomes {
        return Err(invalid("converter source map differs from outcomes"));
    }
    let keys: BTreeSet<_> = draft
        .assets
        .iter()
        .map(|asset| asset.key.as_str())
        .chain(std::iter::once(draft.prefab.key.as_str()))
        .collect();
    if keys.len() != draft.assets.len() + 1 {
        return Err(invalid("duplicate converter candidate key"));
    }
    let mut assets = Vec::new();
    for (index, asset) in draft.assets.iter().enumerate() {
        let (kind, extension, blocks) = match &asset.document.data {
            ResourceDraftData::Model(value) => {
                (AssetKind::Model, "cellmodel", value.blocks.as_slice())
            }
            ResourceDraftData::Material(_) => (AssetKind::Material, "cellmaterial", &[][..]),
            ResourceDraftData::Texture(value) => {
                (AssetKind::Texture, "celltexture", value.blocks.as_slice())
            }
            ResourceDraftData::Animation(_) => (AssetKind::Animation, "cellanimation", &[][..]),
        };
        let bindings = asset
            .bindings
            .iter()
            .map(|(slot, key)| {
                if !keys.contains(key.as_str()) {
                    return Err(invalid("missing converter candidate binding"));
                }
                Ok((
                    slot.clone(),
                    ImportAssetTarget::candidate(CandidateAssetKey::new(key).map_err(sink_error)?),
                ))
            })
            .collect::<Result<_, ImportError>>()?;
        assets.push(GltfCandidate {
            key: CandidateAssetKey::new(&asset.key).map_err(sink_error)?,
            kind,
            path: AssetPath::new(format!("resource-{index:04}.{extension}")).map_err(sink_error)?,
            display_name: asset.name.clone(),
            document: asset.document.encode()?,
            blocks: blocks.to_vec(),
            bindings,
        });
    }
    if !draft.assets.iter().any(|asset| {
        asset.key == draft.prefab.model_key
            && matches!(asset.document.data, ResourceDraftData::Model(_))
    }) {
        return Err(invalid(
            "Prefab binding does not reference a generated Model",
        ));
    }
    if draft.prefab.document.animation_count as usize != draft.prefab.animation_keys.len()
        || draft
            .prefab
            .animation_keys
            .iter()
            .collect::<BTreeSet<_>>()
            .len()
            != draft.prefab.animation_keys.len()
        || draft.prefab.animation_keys.iter().any(|key| {
            !draft.assets.iter().any(|asset| {
                asset.key == *key && matches!(asset.document.data, ResourceDraftData::Animation(_))
            })
        })
    {
        return Err(invalid(
            "Prefab animation binding does not reference a generated Animation",
        ));
    }
    let mut prefab_bindings = BTreeMap::from([(
        cell_3d::document::PREFAB_MODEL_BINDING.into(),
        ImportAssetTarget::candidate(
            CandidateAssetKey::new(&draft.prefab.model_key).map_err(sink_error)?,
        ),
    )]);
    for (index, key) in draft.prefab.animation_keys.iter().enumerate() {
        prefab_bindings.insert(
            cell_3d::document::PrefabImportDraft::animation_binding(index),
            ImportAssetTarget::candidate(CandidateAssetKey::new(key).map_err(sink_error)?),
        );
    }
    assets.push(GltfCandidate {
        key: CandidateAssetKey::new(&draft.prefab.key).map_err(sink_error)?,
        kind: AssetKind::Prefab,
        path: AssetPath::new("prefab.prefab").map_err(sink_error)?,
        display_name: draft.prefab.name.clone(),
        document: draft.prefab.document.encode()?,
        blocks: Vec::new(),
        bindings: prefab_bindings,
    });
    let mut source_blocks = BTreeMap::<BlobId, DataBlock>::new();
    let mut sources = Vec::new();
    for file in &draft.files {
        let mut chunks = Vec::new();
        for chunk in &file.chunks {
            let next_role = format!("source-{}", source_blocks.len());
            let block = source_blocks
                .entry(chunk.blob)
                .or_insert_with(|| DataBlock {
                    role: next_role,
                    blob: chunk.blob,
                    len: chunk.len,
                });
            if block.len != chunk.len {
                return Err(invalid("conflicting source block lengths"));
            }
            chunks.push(BlobSpan {
                role: block.role.clone(),
                offset: 0,
                len: chunk.len,
            });
        }
        let kind = match file.kind {
            cell_3d_tools::SourceFileKind::Root => SourceFileKind::Root,
            cell_3d_tools::SourceFileKind::Dependency => SourceFileKind::Dependency,
            cell_3d_tools::SourceFileKind::EmbeddedImage => SourceFileKind::EmbeddedImage,
            cell_3d_tools::SourceFileKind::Sidecar => SourceFileKind::Sidecar,
        };
        sources.push(SourceFileSnapshot {
            kind,
            source: file.source.clone(),
            name: file.path.clone(),
            digest: file.digest,
            len: file.len,
            chunks,
        });
    }
    let blocks: Vec<_> = source_blocks.into_values().collect();
    let sidecar = draft
        .sidecar
        .entries
        .iter()
        .map(|(locator, id)| SourceLocator {
            locator: locator.clone(),
            source: SourceIdentity {
                project_namespace: draft.sidecar.project_namespace.clone(),
                object: id.clone(),
            },
        })
        .collect();
    let mut bindings = BTreeMap::new();
    let mut objects = Vec::new();
    for outcome in draft.outcomes {
        let (target_slot, local_id) = if let Some(target) = outcome.target {
            if !keys.contains(target.key.as_str()) {
                return Err(invalid("unknown provenance target"));
            }
            let key = CandidateAssetKey::new(&target.key).map_err(sink_error)?;
            bindings.insert(
                target.key.clone(),
                ImportAssetTarget::Candidate { key, pinned: true },
            );
            (Some(target.key), target.local_id)
        } else {
            (None, None)
        };
        objects.push(ImportedObjectDraft {
            source: outcome.source,
            target_slot,
            local_id,
            fidelity: outcome.fidelity,
            losses: outcome.losses,
            required_action: outcome.required_action,
        });
    }
    let l = &options.limits;
    let record = ImportRecordDraft {
        schema_id: "cell.import_record_draft".into(),
        schema_version: 1,
        recipe: ImportRecipe {
            format: if draft.importer.profile.starts_with("cell.gltf-animated") {
                "gltf.animated.v1".into()
            } else {
                "gltf.static.v2".into()
            },
            root_name: options.source_name.clone(),
            selected_scene: Some(draft.selected_scene),
            snapshot_digest: draft.snapshot_digest,
            sidecar,
        },
        blocks,
        sources,
        importer: draft.importer,
        objects,
        warnings: draft.warnings,
        budget: ReportBudget {
            max_input_bytes: l.max_input_bytes,
            max_decoded_bytes: l.max_decoded_bytes,
            max_output_bytes: l.max_output_bytes,
            max_input_objects: l.max_objects as u64,
            max_output_assets: l.max_assets as u64,
            max_output_blobs: l.max_output_blocks as u64,
        },
        statistics: draft.statistics,
    };
    if keys.contains("import-record") {
        return Err(invalid("reserved import record key"));
    }
    assets.push(GltfCandidate {
        key: CandidateAssetKey::new("import-record").map_err(sink_error)?,
        kind: AssetKind::Custom(IMPORT_RECORD_KIND.into()),
        path: AssetPath::new("source.cellimport").map_err(sink_error)?,
        display_name: format!("{} source", source_label(&options.source_name)),
        document: record.encode()?,
        blocks: record.blocks,
        bindings,
    });
    Ok(assets)
}
