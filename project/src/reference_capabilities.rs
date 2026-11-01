//! 原 Session 的有效 producer 投影；schema 注册、当前权限与动态准入分别表达。
use super::*;
use crate::reference_format as refs;
const MAX_CREATION_QUERY_KINDS: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEffectiveCapabilitiesQuery {
    pub project: db::ProjectId,
    pub expected_revision: ProjectRevision,
    pub expected_cursor: ProjectEditCursor,
    pub asset: Option<db::AssetId>,
    /// Host 请求的候选类型；不由 Core 猜测应用模板或按扩展名分派。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub create_kinds: Vec<db::AssetKind>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEffectiveCommandCapability {
    pub tag: String,
    /// 只表示该 Session 有正式 producer；不是语义 schema 的注册状态。
    pub implemented: bool,
    pub authorized: bool,
    /// 原 producer 存在、当前 Session 可写且原 Principal 已获所需权限。
    /// Busy、参数约束与物理来源仍须由正式 prepare 判定。
    pub supported: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEffectiveOperationCapability {
    pub operation: String,
    pub implemented: bool,
    pub authorized: bool,
    pub supported: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEffectiveAssetCreationCapability {
    pub kind: db::AssetKind,
    pub implemented: bool,
    pub authorized: bool,
    pub supported: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEffectiveCapabilities {
    pub project: db::ProjectId,
    pub revision: ProjectRevision,
    pub cursor: ProjectEditCursor,
    pub authority_profile: String,
    pub query_scope: String,
    pub asset: Option<db::AssetId>,
    pub normal_project_ready: bool,
    pub commands: Vec<ProjectEffectiveCommandCapability>,
    pub domain_operations: Vec<ProjectEffectiveOperationCapability>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asset_creation: Vec<ProjectEffectiveAssetCreationCapability>,
    pub settings_fields: Vec<String>,
    pub unchanged_settings_fields: Vec<String>,
    pub limitations: Vec<String>,
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// 无 I/O、无正文物化的原 Session 查询。平台 Port 在调用前验证原物理来源；
    /// 该快照既不授予写权限，也不能替代 prepare 的参数、预算与最新来源校验。
    pub fn query_effective_capabilities(
        &self,
        principal: &PrincipalContext,
        query: &ProjectEffectiveCapabilitiesQuery,
    ) -> Result<ProjectEffectiveCapabilities, ProjectCommandError> {
        if query.project != self.state.catalog.project_id {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "capability query belongs to another project",
            ));
        }
        self.authorize(principal, "project.view")?;
        if query.expected_revision != self.revision || query.expected_cursor != self.edit_cursor() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "capability query source changed",
            ));
        }
        let reference = self.reference.as_ref().ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "effective producer query requires reference authority",
            )
        })?;
        let writable = self.access_mode == ProjectAccessMode::Writable;
        if query.create_kinds.len() > MAX_CREATION_QUERY_KINDS {
            return Err(refs::budget("creation capability kind count"));
        }
        if query.create_kinds.iter().any(|kind| matches!(kind,
            db::AssetKind::Custom(value) if value.is_empty() || value.len() > 128 || value.chars().any(char::is_control))) {
            return Err(refs::invalid("creation capability custom kind must be a bounded nonempty name"));
        }
        let create_authorized = self.authorize(principal, "project.resource.create").is_ok();
        let known = self
            .state
            .catalog
            .assets
            .len()
            .checked_add(self.state.catalog.retired_assets.len())
            .ok_or_else(|| refs::budget("creation capability identity count"))?;
        let mut asset_creation = Vec::new();
        for kind in &query.create_kinds {
            if asset_creation
                .iter()
                .any(|row: &ProjectEffectiveAssetCreationCapability| row.kind == *kind)
            {
                continue;
            }
            let mut matching = self
                .domain_adapters
                .iter()
                .filter(|adapter| adapter.supports(kind));
            let adapter = matching.next();
            let reason = if matching.next().is_some() {
                Some("ambiguous_domain")
            } else if let Some(adapter) = adapter {
                if refs::descriptor(adapter.as_ref()).is_err() {
                    Some("no_persistence_profile")
                } else if !adapter
                    .initial_document_size_upper_bound()
                    .is_some_and(|bound| {
                        bound > 0
                            && adapter
                                .persistence_descriptor()
                                .is_some_and(|profile| bound as u64 <= profile.max_body_bytes)
                    })
                {
                    Some("no_creation_factory")
                } else {
                    None
                }
            } else {
                Some("no_domain")
            };
            let implemented = reason.is_none();
            let reason = reason.or_else(|| {
                if !create_authorized {
                    Some("permission_denied")
                } else if !writable {
                    Some("read_only")
                } else if self.state.catalog.assets.len() >= refs::MAX_ACTIVE_AUTHORS {
                    Some("owner_limit")
                } else if known >= refs::MAX_KNOWN_RESOURCE_IDENTITIES {
                    Some("known_identity_limit")
                } else {
                    None
                }
            });
            asset_creation.push(ProjectEffectiveAssetCreationCapability {
                kind: kind.clone(),
                implemented,
                authorized: create_authorized,
                supported: reason.is_none(),
                reason: reason.map(str::to_owned),
            });
        }
        let mut commands = Vec::new();
        let push = |commands: &mut Vec<ProjectEffectiveCommandCapability>,
                    tag: &str,
                    implemented: bool,
                    authorized: bool,
                    scope: bool| {
            let reason = if !implemented {
                Some("no_producer".into())
            } else if scope {
                Some("requires_asset_query".into())
            } else if !authorized {
                Some("permission_denied".into())
            } else if !writable {
                Some("read_only".into())
            } else {
                None
            };
            commands.push(ProjectEffectiveCommandCapability {
                tag: tag.into(),
                implemented,
                authorized,
                supported: implemented && authorized && writable && !scope,
                reason,
            });
        };
        // 仅R4A已安装的五个非引用字段；main/icon仍由Core前置保持原值。
        let settings_implemented = true;
        let settings_authorized = self.authorize(principal, "project.settings.edit").is_ok()
            && self
                .authorize_settings_main(
                    principal,
                    crate::settings::current_settings(&self.state).main,
                )
                .is_ok();
        push(
            &mut commands,
            "update_project_settings",
            settings_implemented,
            settings_authorized,
            false,
        );
        push(
            &mut commands,
            "save_settings",
            settings_implemented,
            settings_authorized,
            false,
        );
        // 原 profile 保证 resident owners<=MAX_ACTIVE_AUTHORS；查询只核这些现有owner，不扫描全Catalog。
        // 未支持的拓扑不在此伪造能力，具体选择/预算仍由prepare判定。
        let save_authorized = (reference.settings == reference.selected_settings
            || settings_authorized)
            && reference.owners.keys().all(|asset| {
                ["asset.view", "project.domain.commit"]
                    .iter()
                    .all(|capability| {
                        self.authorize_requirement(
                            principal,
                            &crate::AuthorizationRequirement::asset(
                                &self.state.catalog,
                                capability,
                                *asset,
                            ),
                        )
                        .is_ok()
                    })
            });
        let save_authorized = save_authorized
            && (reference.folders_ref == reference.selected_folders_ref
                || self.authorize(principal, "project.domain.commit").is_ok());
        push(
            &mut commands,
            "create_folder",
            true,
            self.authorize(principal, "project.resource.create").is_ok(),
            false,
        );
        for (tag, capability) in [
            ("rename_entry", "project.resource.rename"),
            ("move_entries", "project.resource.move"),
            ("delete_entries", "project.resource.delete"),
            ("restore_entries", "project.resource.restore"),
        ] {
            push(
                &mut commands,
                tag,
                true,
                self.authorize(principal, capability).is_ok(),
                false,
            );
        }
        let save_authorized = save_authorized
            && (super::reference_asset_paths::same_paths(
                &self.state.catalog,
                reference.selected_resource_catalog_value.as_ref(),
            ) || self.authorize(principal, "project.domain.commit").is_ok());
        let save_authorized = save_authorized
            && (reference.archive == reference.selected_archive
                || self.authorize(principal, "project.domain.commit").is_ok());
        push(
            &mut commands,
            "create_asset",
            self.domain_adapters.iter().any(|a| {
                a.persistence_descriptor().is_some()
                    && a.initial_document_size_upper_bound().is_some()
            }),
            self.authorize(principal, "project.resource.create").is_ok(),
            false,
        );
        if !asset_creation.is_empty() {
            let aggregate = commands
                .last_mut()
                .expect("create capability just appended");
            aggregate.implemented = asset_creation.iter().any(|row| row.implemented);
            aggregate.supported = asset_creation.iter().any(|row| row.supported);
            aggregate.reason = if aggregate.supported {
                None
            } else {
                asset_creation
                    .iter()
                    .find(|row| row.implemented)
                    .or_else(|| asset_creation.first())
                    .and_then(|row| row.reason.clone())
            };
        }
        push(
            &mut commands,
            "duplicate_assets",
            true,
            self.authorize(principal, "project.resource.duplicate")
                .is_ok()
                && self.authorize(principal, "project.resource.create").is_ok(),
            query.asset.is_none(),
        );
        push(
            &mut commands,
            "set_entrypoint",
            true,
            self.authorize(principal, "project.resource.set_entrypoint")
                .is_ok(),
            false,
        );
        push(&mut commands, "save_all", true, save_authorized, false);
        push(
            &mut commands,
            "commit_working_copy",
            true,
            true,
            query.asset.is_none(),
        );
        let undo_authorized = self.history.next_undo().is_none_or(|entry| {
            self.authorize_history_change_set(principal, entry, true)
                .is_ok()
                && entry
                    .authorization_requirements(true)
                    .iter()
                    .all(|required| self.authorize_requirement(principal, required).is_ok())
        });
        let redo_authorized = self.history.next_redo().is_none_or(|entry| {
            self.authorize_history_change_set(principal, entry, false)
                .is_ok()
                && entry
                    .authorization_requirements(false)
                    .iter()
                    .all(|required| self.authorize_requirement(principal, required).is_ok())
        });
        push(&mut commands, "undo", true, undo_authorized, false);
        push(&mut commands, "redo", true, redo_authorized, false);
        let mut domain_operations = Vec::new();
        if let Some(asset) = query.asset {
            if !self.state.catalog.assets.contains_key(&asset) {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::TargetNotFound,
                    "capability asset is absent",
                ));
            }
            let required =
                crate::AuthorizationRequirement::asset(&self.state.catalog, "asset.view", asset);
            self.authorize_requirement(principal, &required)?;
            let adapter = self.adapter_for(asset)?;
            let authorized = self
                .authorize_requirement(
                    principal,
                    &crate::AuthorizationRequirement::asset(
                        &self.state.catalog,
                        "project.domain.edit",
                        asset,
                    ),
                )
                .is_ok();
            let descriptor = adapter.persistence_descriptor();
            let resident = descriptor.is_some_and(|profile| {
                self.state
                    .working_copies
                    .get(&asset)
                    .and_then(|copy| copy.bytes.working_state())
                    .is_some_and(|body| body.schema() == profile.working_schema)
            });
            if let Some(profile) = descriptor {
                for operation in profile.operations {
                    let implemented = resident;
                    domain_operations.push(ProjectEffectiveOperationCapability {
                        operation: (*operation).into(),
                        implemented,
                        authorized,
                        supported: implemented && authorized && writable,
                        reason: if !implemented {
                            Some("resident_producer_unavailable".into())
                        } else if !authorized {
                            Some("permission_denied".into())
                        } else if !writable {
                            Some("read_only".into())
                        } else {
                            None
                        },
                    });
                }
            }
            push(
                &mut commands,
                "apply_semantic_action",
                !domain_operations.is_empty(),
                authorized,
                false,
            );
            // Commit 的真正授权是原精确资产作用域，不能用 Host delegation 替代。
            if let Some(item) = commands
                .iter_mut()
                .find(|item| item.tag == "commit_working_copy")
            {
                item.authorized = self
                    .authorize_requirement(
                        principal,
                        &crate::AuthorizationRequirement::asset(
                            &self.state.catalog,
                            "project.domain.commit",
                            asset,
                        ),
                    )
                    .is_ok();
                item.supported =
                    item.authorized && writable && reference.owners.contains_key(&asset);
                item.reason = if !reference.owners.contains_key(&asset) {
                    Some("no_producer".into())
                } else if !item.authorized {
                    Some("permission_denied".into())
                } else if !writable {
                    Some("read_only".into())
                } else {
                    None
                };
            }
        } else {
            push(&mut commands, "apply_semantic_action", true, true, true);
        }
        push(
            &mut commands,
            "import_resource_graph",
            true,
            self.authorize(principal, "project.resource.import").is_ok(),
            false,
        );
        for tag in [
            "refresh_project_settings",
            "import_files",
            "replace_asset_content",
            "extract_domain_artifact",
            "create_checkpoint",
            "restore_checkpoint",
            "discard_all_session_edits",
            "reload_external_changes",
            "close_project",
        ] {
            push(&mut commands, tag, false, false, false);
        }
        let limitations = vec![
            "bounded_16_active_16_selected".into(),
            "canonical_registered_import_domains".into(),
            "exact_pinned_resource_closure".into(),
            "historical_floating_author_relations_unsupported".into(),
            "copy_selected_resource_closure_required".into(),
            "asset_or_folder_homogeneous_path_targets".into(),
            "asset_paths_save_all_only".into(),
            "mixed_asset_folder_move_unsupported".into(),
            "request_admission_required".into(),
            "known_identities_2048".into(),
            "born_or_physical_absent_document_requires_save_all".into(),
            "original_identity_resource_lifecycle".into(),
            "folder_identity_is_path".into(),
            "standard_folders_seed_only".into(),
        ];
        Ok(ProjectEffectiveCapabilities {
            project: query.project,
            revision: self.revision,
            cursor: self.edit_cursor(),
            authority_profile: "reference_canonical_resources_v1".into(),
            query_scope: if query.asset.is_some() {
                "asset"
            } else {
                "project"
            }
            .into(),
            asset: query.asset,
            normal_project_ready: false,
            commands,
            domain_operations,
            asset_creation,
            settings_fields: [
                "name",
                "author",
                "description",
                "version",
                "raytracing_enabled",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            unchanged_settings_fields: vec!["main".into(), "icon".into()],
            limitations,
        })
    }
}
