//! Explicit reconciliation on the original Project port. It never replays or guesses absence.
use super::*;
use cell_3d::{
    asset::{AssetData, AssetDocument, PixelFormat},
    import_record::{HDR_TEXTURE_RECIPE, IMPORT_RECORD_KIND, ImportRecord},
};
#[derive(Clone, Debug)]
pub(crate) struct HdrWitness {
    pub texture: cell_project::ImportAssetIdentity,
    pub record: cell_project::ImportAssetIdentity,
    pub source: SourceIdentity,
    pub source_sha: db::BlobId,
    pub source_len: u64,
    pub max_output_blocks: usize,
}
impl HdrWitness {
    pub(super) fn from_preview(
        preview: &cell_project::ProjectCommandPreview,
        source: SourceIdentity,
        source_sha: db::BlobId,
        source_len: u64,
        max_output_blocks: usize,
    ) -> Option<Self> {
        if preview.imported_assets.len() != 2 {
            return None;
        }
        let texture = *preview
            .imported_assets
            .get(&cell_project::CandidateAssetKey::new("hdr-texture").ok()?)?;
        let record = *preview
            .imported_assets
            .get(&cell_project::CandidateAssetKey::new("hdr-source-record").ok()?)?;
        if texture.revision.is_none() || record.revision.is_none() || texture.asset == record.asset
        {
            return None;
        }
        Some(Self {
            texture,
            record,
            source,
            source_sha,
            source_len,
            max_output_blocks,
        })
    }
}
pub(super) enum HdrVerified {
    Published(cell_project::ProjectRevision),
    Cleaned,
    NotPublished,
}
pub(crate) struct HdrVerificationReply {
    pub(super) owner: Arc<RetainedHdrImport>,
    pub(super) read_session: ProjectSessionHandle,
    pub(super) result: Result<HdrVerified, ProjectSessionPortError>,
    pub(super) history_reset: bool,
}
fn pending(message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::RecoveryRequired,
        "verify HDR import outcome",
        message,
    )
}
pub(super) fn apply_requires_recovery(
    port: &dyn cell_project::ProjectSessionPort,
    result: &cell_project::ProjectCommandResult,
) -> bool {
    if result.diagnostics.iter().any(|diagnostic| {
        matches!(
            diagnostic.code,
            ProjectErrorCode::RecoveryRequired | ProjectErrorCode::FaultedSession
        )
    }) {
        return true;
    }
    // The result wrapper alone does not prove that a partial publication failed.
    port.current_explorer_snapshot().is_err()
        || port.current_catalog().is_err()
        || port.poll_external_changes().is_err()
}
pub(super) fn catalog_membership(
    owner: &RetainedHdrImport,
    witness: &HdrWitness,
    read_session: &ProjectSessionHandle,
) -> Result<cell_project::ProjectRevision, ProjectSessionPortError> {
    let port = read_session.as_ref();
    if owner.session.has_unsaved_author_changes()? {
        return Err(pending(
            "原会话有未保存作者修改，保留原数据与owner，不通过另一会话核实",
        ));
    }
    let snapshot = port.current_explorer_snapshot().map_err(|e| {
        pending(format!(
            "原会话需要恢复：{e}；未settled发布请显式选择「恢复 HDR 发布（重置撤销历史）」；只读查看不能替代writer恢复，核实不会自动恢复或重载"
        ))
    })?;
    if snapshot.project_id != owner.project {
        return Err(pending("原项目身份不匹配"));
    }
    if port.has_unsaved_author_changes()?
        || snapshot
            .entries
            .iter()
            .any(|entry| entry.state == cell_project::ProjectEntryState::Dirty)
    {
        return Err(pending(
            "原项目仍有未保存作者修改；保留修改与导入见证，先显式保存/处理后再核实，不自动reload",
        ));
    }
    let revision = cell_project::ProjectRevision::new(snapshot.generation);
    port.authorize_asset_views(
        owner.project,
        &[witness.texture.asset, witness.record.asset],
        revision,
    )?;
    let catalog = port.current_catalog()?;
    if catalog.project_id != owner.project {
        return Err(pending("Catalog项目身份不匹配"));
    }
    for (identity, kind, relative) in [
        (
            &witness.texture,
            db::AssetKind::Texture,
            &owner.job.target().texture_path,
        ),
        (
            &witness.record,
            db::AssetKind::Custom(IMPORT_RECORD_KIND.into()),
            &owner.job.target().record_path,
        ),
    ] {
        let full = match &owner.job.target().destination {
            ProjectEntryRef::Project { .. } => relative.as_str().to_owned(),
            ProjectEntryRef::Folder { path } => format!("{}/{}", path.as_str(), relative.as_str()),
            _ => return Err(pending("原导入目录不是项目/目录")),
        };
        let asset=catalog.assets.get(&identity.asset).filter(|asset|asset.id==identity.asset&&asset.kind==kind&&asset.path.as_str()==full&&asset.current_revision==identity.revision).ok_or_else(||pending("当前Catalog未含确切导入Asset/Revision/kind/path；缺输出不证明未发布，不能按同路径其它ID认定成功"))?;
        let version = identity
            .revision
            .ok_or_else(|| pending("导入见证缺少精确Revision"))?;
        if catalog.revisions.get(&version).is_none_or(|version| {
            version.asset_id != asset.id || version.id != identity.revision.unwrap()
        }) {
            return Err(pending("导入Revision的完整身份不匹配"));
        }
        if !snapshot.entries.iter().any(|entry|entry.key==ProjectEntryRef::Asset{id:identity.asset}&&matches!(&entry.kind,cell_project::ProjectEntryKind::Asset{asset_kind} if *asset_kind==kind)&&entry.relative_path.as_ref().is_some_and(|path|path.as_str()==full)) {return Err(pending("授权Explorer未确认确切输出"));}
    }
    let final_snapshot = port.current_explorer_snapshot()?;
    if final_snapshot.project_id != owner.project
        || final_snapshot.generation != snapshot.generation
    {
        return Err(pending("核实Catalog期间原项目版本变化"));
    }
    Ok(revision)
}
async fn blob(
    owner: &RetainedHdrImport,
    identity: cell_project::ImportAssetIdentity,
    role: &str,
    revision: cell_project::ProjectRevision,
    read_session: &ProjectSessionHandle,
    context: &OperationContext,
    remaining: &mut u64,
) -> Result<Vec<u8>, ProjectSessionPortError> {
    let asset_revision = identity
        .revision
        .ok_or_else(|| pending("见证缺少Revision"))?;
    let catalog = read_session.current_catalog()?;
    let reference = catalog
        .revisions
        .get(&asset_revision)
        .filter(|image| image.asset_id == identity.asset)
        .and_then(|image| image.blobs.iter().find(|blob| blob.role == role))
        .ok_or_else(|| pending("确切输出缺少声明blob role"))?;
    if reference.len > 4 * 1024 * 1024 {
        return Err(pending("核实blob超过既有4MiB预算"));
    }
    context
        .check(reference.len)
        .map_err(|e| pending(e.to_string()))?;
    *remaining = remaining
        .checked_sub(reference.len)
        .ok_or_else(|| pending("HDR核实累计读取超128MiB预算"))?;
    let result = read_session
        .read_resource_blob(
            cell_project::ProjectResourceBlobRequest {
                project: owner.project,
                asset: identity.asset,
                revision: asset_revision,
                role: role.into(),
                max_bytes: reference.len,
                expected_project_revision: Some(revision),
            },
            context.clone(),
        )
        .await?;
    context.check(0).map_err(|e| pending(e.to_string()))?;
    if result.bytes.capacity() as u64 > 4 * 1024 * 1024 {
        return Err(pending("HDR核实blob实际capacity超4MiB预算"));
    }
    if result.project != owner.project
        || result.asset != identity.asset
        || result.revision != asset_revision
        || result.project_revision != revision
        || result.role != role
        || result.blob != reference.blob
        || result.bytes.len() as u64 != reference.len
        || db::BlobId::for_bytes(&result.bytes) != reference.blob
    {
        return Err(pending("授权blob身份/版本/长度/SHA不匹配"));
    }
    Ok(result.bytes)
}
pub(super) async fn verify(
    owner: &RetainedHdrImport,
    read_session: &ProjectSessionHandle,
    context: &OperationContext,
) -> Result<HdrVerified, ProjectSessionPortError> {
    context.check(0).map_err(|e| pending(e.to_string()))?;
    if owner.unknown_write && owner.author_cursor.is_some() {
        return Err(pending(
            "HDR会话接受结果未知；持久Head未推进不能证明作者修改未被接受，保留原会话与见证，不退休暂存或重试",
        ));
    }
    if owner.session.manifest().project_id != owner.project
        || read_session.manifest().project_id != owner.project
    {
        return Err(pending("核实会话跨项目，不退休原run"));
    }
    if owner.session.has_unsaved_author_changes()? || read_session.has_unsaved_author_changes()? {
        return Err(pending("原项目仍有未保存作者修改；保留owner，不退休原run"));
    }
    if !owner.unknown_write {
        owner.job.cancel(owner.session.as_ref()).await?;
        return Ok(HdrVerified::Cleaned);
    }
    let witness = match owner.witness.as_ref() {
        Some(witness) => witness,
        None => {
            return prove_not_published(
                owner,
                context,
                pending("未知结果缺prepare见证；不能推断未发布"),
            )
            .await;
        }
    };
    let mut remaining = 128 * 1024 * 1024;
    let revision = match catalog_membership(owner, witness, read_session) {
        Ok(revision) => revision,
        Err(error)
            if matches!(
                error.code(),
                ProjectSessionErrorCode::NotFound | ProjectSessionErrorCode::RecoveryRequired
            ) =>
        {
            return prove_not_published(owner, context, error).await;
        }
        Err(error) => return Err(error),
    };
    let texture_bytes = blob(
        owner,
        witness.texture,
        "content",
        revision,
        read_session,
        context,
        &mut remaining,
    )
    .await?;
    let texture = AssetDocument::decode(&texture_bytes).map_err(|e| pending(e.to_string()))?;
    let AssetData::Texture(texture_body) = &texture.data else {
        return Err(pending("确切Texture输出不是Texture文档"));
    };
    if texture_body.format != PixelFormat::Rgba16Float {
        return Err(pending("确切HDRTexture格式改变"));
    }
    let catalog = read_session.current_catalog()?;
    let manifest = &catalog
        .revisions
        .get(
            &witness
                .texture
                .revision
                .ok_or_else(|| pending("Texture见证缺版本"))?,
        )
        .filter(|version| version.asset_id == witness.texture.asset)
        .ok_or_else(|| pending("读取期间Texture确切版本被移除/改变"))?
        .blobs;
    let auxiliary: Vec<_> = manifest
        .iter()
        .filter(|blob| blob.role != "content")
        .cloned()
        .collect();
    texture
        .validate_blob_manifest(&auxiliary)
        .map_err(|e| pending(e.to_string()))?;
    for block in &texture_body.blocks {
        let bytes = blob(
            owner,
            witness.texture,
            &block.role,
            revision,
            read_session,
            context,
            &mut remaining,
        )
        .await?;
        texture
            .validate_blob(&block.role, &bytes)
            .map_err(|e| pending(e.to_string()))?;
    }
    let record_bytes = blob(
        owner,
        witness.record,
        "content",
        revision,
        read_session,
        context,
        &mut remaining,
    )
    .await?;
    let record = ImportRecord::decode(&record_bytes).map_err(|e| pending(e.to_string()))?;
    let record_manifest = &catalog
        .revisions
        .get(
            &witness
                .record
                .revision
                .ok_or_else(|| pending("Record见证缺版本"))?,
        )
        .filter(|version| version.asset_id == witness.record.asset)
        .ok_or_else(|| pending("读取期间Record确切版本被移除/改变"))?
        .blobs;
    let record_auxiliary: Vec<_> = record_manifest
        .iter()
        .filter(|blob| blob.role != "content")
        .cloned()
        .collect();
    record
        .validate_blob_manifest(&record_auxiliary)
        .map_err(|e| pending(e.to_string()))?;
    if record.recipe.format != HDR_TEXTURE_RECIPE
        || record.references()
            != vec![cell_3d::asset::AssetRef {
                asset: witness.texture.asset,
                revision: witness.texture.revision,
            }]
        || record.sources.len() != 1
        || record.sources[0].source != witness.source
        || record.sources[0].digest != witness.source_sha
        || record.sources[0].len != witness.source_len
    {
        return Err(pending(
            "真实来源Record/SourceIdentity/SHA/len/固定Texture pin与prepare见证不符",
        ));
    }
    if witness.source_len > 64 * 1024 * 1024 {
        return Err(pending("原HDR来源超过64MiB核实预算"));
    }
    let mut source = Vec::new();
    source
        .try_reserve_exact(witness.source_len as usize)
        .map_err(|_| pending("来源核实分配失败"))?;
    if source.capacity() as u64 > 64 * 1024 * 1024 {
        return Err(pending("来源核实实际capacity超64MiB预算"));
    }
    if record.sources[0].chunks.len() > witness.max_output_blocks
        || texture_body
            .blocks
            .len()
            .checked_add(record.blocks.len())
            .is_none_or(|count| count > witness.max_output_blocks)
    {
        return Err(pending("来源核实分块数超过原导入冻结预算"));
    }
    for span in &record.sources[0].chunks {
        context.check(0).map_err(|e| pending(e.to_string()))?;
        let bytes = blob(
            owner,
            witness.record,
            &span.role,
            revision,
            read_session,
            context,
            &mut remaining,
        )
        .await?;
        record
            .validate_blob(&span.role, &bytes)
            .map_err(|e| pending(e.to_string()))?;
        let end = span
            .offset
            .checked_add(span.len)
            .ok_or_else(|| pending("来源span溢出"))?;
        let part = bytes
            .get(span.offset as usize..end as usize)
            .ok_or_else(|| pending("来源span越界"))?;
        if source
            .len()
            .checked_add(part.len())
            .is_none_or(|len| len > witness.source_len as usize)
        {
            return Err(pending("原来源重组长度超预算"));
        }
        source.extend_from_slice(part);
    }
    if source.len() as u64 != witness.source_len
        || db::BlobId::for_bytes(&source) != witness.source_sha
    {
        return Err(pending("原HDR来源重组SHA/长度与prepare见证不符"));
    }
    if catalog_membership(owner, witness, read_session)? != revision {
        return Err(pending("核实读取期间原项目版本改变，保留owner"));
    }
    // Already authoritative and unfaulted: consuming this witness needs no reload/history reset.
    Ok(HdrVerified::Published(revision))
}

async fn prove_not_published(
    owner: &RetainedHdrImport,
    context: &OperationContext,
    error: ProjectSessionPortError,
) -> Result<HdrVerified, ProjectSessionPortError> {
    // Only the original opaque run and Project's settled full-Head proof authorize retirement.
    match owner
        .job
        .retire_if_not_published(owner.session.as_ref(), context.clone())
        .await
    {
        Ok(true) => Ok(HdrVerified::NotPublished),
        Ok(false) => Err(error),
        Err(proof_error) => Err(pending(format!(
            "{error}; 原run未发布核实未完成：{proof_error}"
        ))),
    }
}
