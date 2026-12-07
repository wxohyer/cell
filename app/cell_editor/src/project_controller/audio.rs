//! Authorized audio choices and validated raw imports; publication remains one Project Command.
use super::*;
use scene_editor_frontend::inspector_audio::AudioClipOption;
impl ProjectController {
    pub(crate) fn audio_asset_version(
        &self,
        asset: AssetId,
    ) -> Option<crate::audio_preview::AssetVersion> {
        Some(crate::audio_preview::AssetVersion {
            project: self.current_project_id()?,
            asset,
            revision: self.document_revision?,
            binding: self.session_binding_generation,
        })
    }

    pub(crate) fn audio_asset_session(
        &self,
        version: crate::audio_preview::AssetVersion,
    ) -> Option<ProjectSessionHandle> {
        (self.audio_asset_version(version.asset) == Some(version))
            .then(|| self.session.clone())
            .flatten()
    }

    pub(crate) fn authorize_audio_preview(
        &self,
        component: cell_3d::document::SceneComponentId,
    ) -> Result<(), String> {
        let snapshot = self
            .current_scene_snapshot()
            .map_err(|error| error.status)?;
        let stored = snapshot
            .scene
            .components
            .get(&component)
            .ok_or("试听组件已退休")?;
        let cell_3d::document::SceneComponentKind::AudioSource(source) = &stored.kind else {
            return Err("试听目标不是声音源".into());
        };
        let clip = source.clip.ok_or("请先绑定声音资源")?;
        self.session
            .as_ref()
            .ok_or("项目会话未就绪")?
            .authorize_asset_views(
                snapshot.project,
                &[snapshot.scene_asset, clip.asset],
                snapshot.project_revision,
            )
            .map_err(|error| error.to_string())
    }
    pub fn scene_audio_options(&self) -> Result<Vec<AudioClipOption>, String> {
        self.scene_source_options(&AssetKind::Audio)
    }
    pub(crate) fn scene_surface_sources(
        &self,
    ) -> Result<Vec<scene_editor_frontend::inspector_ui_surface::SurfaceSourceOption>, String> {
        let snapshot = self.current_scene_snapshot().map_err(|e| e.status)?;
        if !self
            .scene_selected_entity()
            .and_then(|id| snapshot.scene.entities.get(&id))
            .is_some_and(|entity| {
                entity.components.iter().any(|id| {
                    matches!(
                        snapshot.scene.components[id].kind,
                        cell_3d::document::SceneComponentKind::UiSurface(_)
                    )
                })
            })
        {
            return Ok(Vec::new());
        }
        self.scene_source_options(&cell_3d::ui_surface::ui_asset_kind())
            .map(|sources| {
                sources
                    .into_iter()
                    .map(|source| {
                        scene_editor_frontend::inspector_ui_surface::SurfaceSourceOption {
                            asset: source.asset,
                            label: source.label,
                        }
                    })
                    .collect()
            })
    }
    fn scene_source_options(&self, kind: &AssetKind) -> Result<Vec<AudioClipOption>, String> {
        let snapshot = self.current_scene_snapshot().map_err(|e| e.status)?;
        let session = self.session.as_ref().ok_or("项目会话未就绪")?;
        let catalog = self.current_catalog()?;
        if catalog.project_id != snapshot.project {
            return Err("场景资源列表项目已改变".into());
        }
        let mut options = Vec::new();
        for asset in catalog.assets.values().filter(|asset| &asset.kind == kind) {
            match session.authorize_asset_views(
                snapshot.project,
                &[asset.id],
                snapshot.project_revision,
            ) {
                Ok(()) => {}
                Err(error) if error.code() == ProjectSessionErrorCode::PermissionDenied => continue,
                Err(error) => return Err(error.to_string()),
            }
            if *kind == AssetKind::Audio {
                let Some(revision) = asset.current_revision else {
                    continue;
                };
                if catalog
                    .revisions
                    .get(&revision)
                    .is_none_or(|record| record.asset_id != asset.id || record.id != revision)
                {
                    return Err("声音版本身份无效".into());
                }
            }
            if options.len() == 2048 {
                return Err("场景资源列表超出预算".into());
            }
            let label = if asset.display_name.trim().is_empty() {
                asset
                    .path
                    .as_str()
                    .rsplit('/')
                    .next()
                    .unwrap_or("资源")
                    .to_owned()
            } else {
                asset.display_name.clone()
            };
            options.push(AudioClipOption {
                asset: asset.id,
                label,
                revision: asset.current_revision,
            });
        }
        let mut counts = std::collections::BTreeMap::new();
        for option in &options {
            *counts.entry(option.label.clone()).or_insert(0usize) += 1;
        }
        for option in &mut options {
            if counts[&option.label] > 1 {
                option.label = catalog.assets[&option.asset].path.as_str().to_owned();
            }
        }
        self.current_scene_snapshot().map_err(|e| e.status)?;
        options.sort_by(|a, b| a.label.cmp(&b.label).then(a.asset.cmp(&b.asset)));
        Ok(options)
    }
    pub fn import_selected_audio(
        &mut self,
        selected: crate::image_file_picker::SelectedImages,
    ) -> ProjectControllerOutcome {
        if self.current_project_id() != Some(selected.project) {
            return outcome("项目已改变，未导入此前选择的声音");
        }
        let target = ProjectBrowserEntryRef {
            source_id: PROJECT_BROWSER_SOURCE_ID.into(),
            entry_key: entry_key(&selected.destination),
        };
        let destination = match self.resolve_destination(Some(&target)) {
            Ok(value) => value,
            Err(error) => return error,
        };
        if destination != selected.destination {
            return outcome("声音目标目录已改变");
        }
        if selected.files.is_empty() || selected.files.len() > 8 {
            return outcome("一次请选择 1 到 8 个声音文件");
        }
        if self.has_pending_operation() {
            return outcome("项目操作正在进行，请稍候");
        }
        let Some(session) = self.session.clone() else {
            return outcome("未打开项目");
        };
        self.dispatch_task(
            move || async move {
                let validate = (|| -> Result<(), String> {
                    let mut decoded = 0u64;
                    let mut encoded = 0u64;
                    for file in &selected.files {
                        encoded = match encoded.checked_add(file.bytes.len() as u64) {
                            Some(n) => n,
                            None => return Err("声音输入预算溢出".into()),
                        };
                        if encoded > 128 * 1024 * 1024 {
                            return Err("声音输入批次超过 128 MiB".into());
                        }
                        let extension = file
                            .name
                            .rsplit('.')
                            .next()
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        if !matches!(extension.as_str(), "wav" | "mp3" | "ogg") {
                            return Err("请选择 WAV、MP3 或 OGG 声音".into());
                        }
                        match cell_audio::decode_clip(Arc::from(file.bytes.as_slice())) {
                            Ok(clip) => {
                                decoded =
                                    match decoded.checked_add(clip.metadata.decoded_bytes as u64) {
                                        Some(n) => n,
                                        None => return Err("声音解码预算溢出".into()),
                                    };
                                if decoded > 256 * 1024 * 1024 {
                                    return Err("声音批次解码后超过 256 MiB".into());
                                }
                            }
                            Err(error) => return Err(format!("声音 {} 无效：{error}", file.name)),
                        }
                    }
                    Ok(())
                })();
                if let Err(error) = validate {
                    return ProjectTaskEvent::Failed(ProjectTaskFailure::Internal(error));
                }
                match session
                    .execute_command(
                        ProjectCommand::ImportFiles {
                            destination,
                            files: selected.files,
                        },
                        "导入声音".into(),
                    )
                    .await
                {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label: "导入声音".into(),
                        effects: CommandCompletionEffects::default(),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            "正在验证并导入声音…".into(),
        )
    }
}
