//! Retained source metadata only. Project resolves the one exact Texture target slot.
use super::*;
use cell_3d::import_record::{
    HDR_TEXTURE_RECIPE, IMPORT_RECORD_KIND, ImportRecipe, ImportRecordDraft, ImportedObjectDraft,
    SourceFileKind as RecordSourceKind, SourceFileSnapshot, SourceLocator, source_snapshot_digest,
};

impl HdrTextureImport {
    /// Build the existing ImportRecord draft for the same candidate graph as `self.asset`.
    /// Bind `self.asset.key` to that Texture candidate with `pinned: true`. Source chunks become
    /// real source-n DataBlocks and ordered BlobSpans; this allocates no AssetId/Revision/UUID.
    /// A Host must attach all these source blocks using the actual StagedBlobs from its Sink.
    pub fn source_record_draft(&self) -> ImportResult<ImportRecordDraft> {
        require(
            self.importer.profile == HDR_TEXTURE_PROFILE,
            "HDR source record importer profile",
        )?;
        require(
            self.file.kind == SourceFileKind::Root && self.file.len > 0,
            "HDR source record requires its one nonempty root file",
        )?;
        self.file
            .source
            .validate()
            .map_err(|e| invalid(e.to_string()))?;
        require(
            source::dependency_path("", &self.file.path)? == self.file.path,
            "HDR source record path must be canonical",
        )?;
        require(
            self.outcome.source == self.file.source,
            "HDR source record outcome identity",
        )?;
        require(
            self.outcome
                .target
                .as_ref()
                .is_some_and(|target| target.key == self.asset.key && target.local_id.is_none()),
            "HDR source record target must be the converted Texture root",
        )?;
        require(
            self.asset.bindings.is_empty(),
            "HDR Texture candidate must not have external bindings",
        )?;
        let ResourceDraftData::Texture(texture) = &self.asset.document.data else {
            return Err(invalid("HDR source record requires a Texture candidate"));
        };
        texture.validate()?;
        require(
            texture.format == PixelFormat::Rgba16Float
                && texture.origin == PixelOrigin::TopLeft
                && texture.mips.len() == 1,
            "HDR source record requires the canonical radiance Texture profile",
        )?;
        require(
            self.statistics.input_bytes == self.file.len
                && self.statistics.input_objects == 1
                && self.statistics.output_assets == 1,
            "HDR source record statistics differ from its one source/output",
        )?;
        if self.file.chunks.len() > MAX_ITEMS {
            return Err(ImportError::Budget("HDR source chunks"));
        }
        let mut by_hash = BTreeMap::<BlobId, DataBlock>::new();
        let mut chunks = Vec::new();
        let mut source_len = 0u64;
        for chunk in &self.file.chunks {
            require(
                chunk.len > 0 && chunk.len <= MAX_BLOB_BYTES,
                "HDR source chunk length",
            )?;
            source_len = source_len
                .checked_add(chunk.len)
                .ok_or(ImportError::Budget("HDR source length"))?;
            let role = format!("source-{}", by_hash.len());
            let block = by_hash.entry(chunk.blob).or_insert_with(|| DataBlock {
                role,
                blob: chunk.blob,
                len: chunk.len,
            });
            require(
                block.len == chunk.len,
                "HDR source hash has conflicting lengths",
            )?;
            chunks.push(BlobSpan {
                role: block.role.clone(),
                offset: 0,
                len: chunk.len,
            });
        }
        require(
            source_len == self.file.len,
            "HDR source chunks do not cover the complete file",
        )?;
        let record = ImportRecordDraft {
            format_generation: cell_3d::FORMAT_GENERATION.into(),
            schema_id: format!("{IMPORT_RECORD_KIND}_draft"),
            schema_version: cell_3d::CURRENT_SCHEMA_VERSION,
            recipe: ImportRecipe {
                format: HDR_TEXTURE_RECIPE.into(),
                root_name: self.file.path.clone(),
                selected_scene: None,
                snapshot_digest: source_snapshot_digest([(
                    self.file.path.as_str(),
                    self.file.digest,
                    self.file.len,
                )])?,
                sidecar: vec![SourceLocator {
                    locator: format!("file/{}", self.file.path),
                    source: self.file.source.clone(),
                }],
            },
            blocks: by_hash.into_values().collect(),
            sources: vec![SourceFileSnapshot {
                kind: RecordSourceKind::Root,
                source: self.file.source.clone(),
                name: self.file.path.clone(),
                digest: self.file.digest,
                len: self.file.len,
                chunks,
            }],
            importer: self.importer.clone(),
            objects: vec![ImportedObjectDraft {
                source: self.outcome.source.clone(),
                target_slot: Some(self.asset.key.clone()),
                local_id: None,
                fidelity: self.outcome.fidelity,
                losses: self.outcome.losses.clone(),
                required_action: self.outcome.required_action.clone(),
            }],
            warnings: self.warnings.clone(),
            budget: self.budget,
            statistics: self.statistics,
        };
        // The candidate remains unresolved. Project will validate the final complete record
        // after replacing its one slot with a real owned baseline revision.
        record.encode()?;
        Ok(record)
    }
}
