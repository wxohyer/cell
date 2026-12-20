//! 原 Settings Command 的 typed 持久 effect。只保存原 source/candidate，
//! Undo/Redo 在当前 Catalog 上应用原 metadata 操作，不覆盖后续保存的 Revision。
use super::*;
use crate::reference_format as refs;

#[path = "reference_settings/catalog_native.rs"]
mod catalog_native;

pub(crate) fn require_fields(
    before: &db::ProjectSettings,
    after: &db::ProjectSettings,
) -> Result<(), ProjectCommandError> {
    refs::require(
        before.main == after.main && before.icon == after.icon,
        "Settings profile requires unchanged main and icon",
    )
}

pub(crate) fn logical_id(
    project: db::ProjectId,
    request: &ProjectSessionEditRequest,
    before: &refs::ObjectRef,
    b: &mut refs::Budget,
) -> Result<db::ChangeSetId, ProjectCommandError> {
    let binding = refs::author_binding(request, b)?;
    Ok(
        cell_id::NamespacedIdGenerator::new(project.into_raw()).derive(format!(
            "reference-settings/1/{}/{}/{}",
            request.command.command_id, binding, before.digest,
        )),
    )
}

/// 真正的Catalog克隆预付闭合原生分配上界；输入编码与原JSON×16工作预留保持。
/// 领域正文仍只共享原typed root，不物化或复制正文；不是进程RSS或峰值替代累计费用。
pub(crate) fn reserve_catalog_copy(
    catalog: &db::ResourceCatalog,
    copies: u64,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    reserve_catalog_allocation(catalog, copies, true, b)
}

/// 已解析Catalog的原生容器费用，不把serde容量增长冒充精确len克隆。
/// 保留原JSON×16上界；仅真实额外clone可使用上面的闭合len walker。
pub(crate) fn reserve_decoded_catalog_native(
    catalog: &db::ResourceCatalog,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    reserve_catalog_allocation(catalog, 1, false, b)
}

fn reserve_catalog_allocation(
    catalog: &db::ResourceCatalog,
    copies: u64,
    cloned: bool,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    let bytes = refs::encode(catalog, refs::DATA_BYTES, b)?;
    let original_single = (bytes.len() as u64)
        .checked_mul(16)
        .and_then(|n| n.checked_add(4096))
        .ok_or_else(|| refs::budget("Settings Catalog clone upper"))?;
    let original = original_single
        .checked_mul(copies)
        .ok_or_else(|| refs::budget("Settings Catalog clone upper"))?;
    drop(bytes);
    // 原JSON×16 work先支付全部原生clone/比较和闭合walker循环；不借此省work。
    b.work(original)?;
    // 两个独立保守上界选较小者；闭合估计溢出/不适合时保留既有JSON×16上界。
    let native_single = if cloned && copies != 0 {
        catalog_clone_native_bound(catalog, original_single)
    } else {
        original_single
    };
    let upper = native_single
        .checked_mul(copies)
        .ok_or_else(|| refs::budget("Settings Catalog native clone upper"))?;
    b.stage(upper)?;
    b.resident(upper)
}

/// 同一完整编码守卫后的原生上界；溢出时沿既有可信JSON×16保守fallback。
fn catalog_clone_native_bound(catalog: &db::ResourceCatalog, original_single: u64) -> u64 {
    catalog_native::clone_bound(catalog)
        .map_or(original_single, |native| native.min(original_single))
}

/// 从确切raw Catalog派生编码投影，只投影原作者reducer已确认的metadata。
/// source的owner pins可能与logical selection不同，不能从作者state反推raw来源。
pub(crate) fn project_catalog_metadata(
    source: &db::ResourceCatalog,
    author: &ProjectResourceState,
    b: &mut refs::Budget,
) -> Result<Arc<db::ResourceCatalog>, ProjectCommandError> {
    reserve_catalog_copy(source, 1, b)?;
    let mut catalog = source.clone();
    catalog
        .project_name
        .clone_from(&author.catalog.project_name);
    catalog
        .project_metadata
        .clone_from(&author.catalog.project_metadata);
    db::validate_catalog(&catalog).map_err(|error| refs::invalid(error.to_string()))?;
    Ok(Arc::new(catalog))
}

#[allow(dead_code)]
pub(super) struct SettingsStage {
    pub change: ProjectChangeSet,
    pub catalog: refs::ObjectRef,
    pub catalog_value: Arc<db::ResourceCatalog>,
    pub settings: refs::ObjectRef,
    pub objects: refs::ObjectBatch,
    pub noop: bool,
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) fn stage_reference_settings(
        &self,
        request: &ProjectSessionEditRequest,
        b: &mut refs::Budget,
    ) -> Result<SettingsStage, ProjectCommandError> {
        let reference = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("Settings authority missing"))?;
        let ProjectCommand::UpdateProjectSettings {
            settings,
            expected_manifest,
        } = &request.command.command
        else {
            return Err(refs::invalid(
                "Settings producer requires its original command",
            ));
        };
        self.authorize(&request.command.principal, "project.settings.edit")?;
        if *expected_manifest != reference.settings.digest {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "Settings source object changed",
            ));
        }
        // 所有Settings值与正反Diff的clone都在原接受预算中预留；拒绝不安装任何候选。
        let values_upper = 8 * 256 * 1024; // 与持久Role::Settings编码上界相同。
        b.work(values_upper)?;
        b.stage(values_upper)?;
        b.resident(values_upper)?;
        let before = crate::settings::current_settings(&self.state);
        require_fields(&before, settings)?;
        self.authorize_settings_main(&request.command.principal, before.main)?;
        super::reference_folders::reserve_state(&self.state, 3, b)?;
        reserve_catalog_copy(&self.state.catalog, 3, b)?;
        let candidate = crate::settings::settings_candidate(&self.state, settings)?;
        let mut change = crate::settings::settings_change(
            &self.state,
            settings,
            logical_id(reference.project, request, &reference.settings, b)?,
            &request.command.label,
        )?;
        self.authorize_change_set(&request.command.principal, &change, false)?;
        let mut objects = refs::ObjectBatch::default();
        if before == *settings {
            return Ok(SettingsStage {
                change,
                catalog: reference.catalog.clone(),
                catalog_value: reference.catalog_value.clone(),
                settings: reference.settings.clone(),
                objects,
                noop: true,
            });
        }
        // cache只作已绑定raw对象的派生值；先复核其完整typed编码，禁止混用logical pins。
        let source = refs::ObjectBatch::default().put(
            reference.project,
            refs::Role::Catalog,
            reference.catalog_value.as_ref(),
            b,
        )?;
        refs::require(
            source == reference.catalog,
            "Settings raw Catalog cache/source mismatch",
        )?;
        let catalog_value =
            project_catalog_metadata(reference.catalog_value.as_ref(), &candidate, b)?;
        let catalog = objects.put(
            reference.project,
            refs::Role::Catalog,
            catalog_value.as_ref(),
            b,
        )?;
        let after = objects.put(reference.project, refs::Role::Settings, settings, b)?;
        let forward_diff = objects.put(
            reference.project,
            refs::Role::Diff,
            &change.forward_changes(),
            b,
        )?;
        let reverse_diff = objects.put(
            reference.project,
            refs::Role::Diff,
            &change.reverse_changes(),
            b,
        )?;
        // 原目录Source独立保存，使历史Settings不受后来路径/目录迁移影响。
        let before_folder_value = super::reference_folders::from_state(&self.state, b)?;
        let before_folders = objects.put(
            reference.project,
            refs::Role::Folders,
            &before_folder_value,
            b,
        )?;
        refs::require(
            before_folders == reference.folders_ref,
            "Settings original folders source mismatch",
        )?;
        let effect = refs::Effect::Settings {
            before_archive: reference.archive.clone(),
            before_folders,
            before_catalog: reference.catalog.clone(),
            after_catalog: catalog.clone(),
            before: reference.settings.clone(),
            after: after.clone(),
            forward_diff,
            reverse_diff,
        };
        let producer = crate::entry_origin::EntryProducer::from_validated_request(
            reference.project,
            &request.command,
            crate::entry_origin::ProducerKind::SessionCommand,
            Some(request.expected.into()),
        );
        change = change.with_fresh_entry_producer(producer)?;
        let original = objects.put(
            reference.project,
            refs::Role::Request,
            &refs::RequestDataBorrowed::Author { value: request },
            b,
        )?;
        let effect_ref = objects.put(reference.project, refs::Role::Effect, &effect, b)?;
        use db::ReversibleOperation;
        let wire = refs::Entry {
            logical_id: change.id,
            label: change.label.clone(),
            origin: refs::Origin::Single {
                request: original.clone(),
            },
            effect: effect_ref,
            forward_requirements: change.authorization_requirements(false).to_vec(),
            reverse_requirements: change.authorization_requirements(true).to_vec(),
            charge: change.estimated_bytes() as u64,
        };
        let stored = objects.put(reference.project, refs::Role::HistoryEntry, &wire, b)?;
        objects.ledger_entry(&stored, &wire, &effect);
        change = change.with_reference_entry(refs::StoredEntry {
            reference: stored,
            effect,
            request: original,
        });
        Ok(SettingsStage {
            change,
            catalog,
            catalog_value,
            settings: after,
            objects,
            noop: false,
        })
    }
}
