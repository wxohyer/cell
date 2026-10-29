//! Recipe 普通资源的真实 codec／reducer／可逆持久增量合同。
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

fn asset() -> AssetId {
    SequenceIdGenerator::new(806_100).generate()
}
fn request(field: &str, value: serde_json::Value, revision: u64) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(806_200 + u128::from(revision)).generate(),
        target: actions::root_ref(asset()),
        operation: actions::n(&format!("render_recipe.{field}_set")),
        expected_revision: Some(revision),
        dry_run: false,
        arguments: std::collections::BTreeMap::from([(
            actions::n(&format!("render_recipe.{field}")),
            actions::semantic(value).unwrap(),
        )]),
    }
}

#[test]
fn recipe_reference_factory_canonical_root_and_profile_are_complete() {
    let adapter = RenderRecipeProjectAdapter::new();
    let first = adapter.create_document(asset()).unwrap();
    assert_eq!(first, adapter.create_document(asset()).unwrap());
    assert!(first.len() <= adapter.initial_document_size_upper_bound().unwrap());
    assert_eq!(
        adapter.canonical_image_bytes(asset(), &first).unwrap(),
        first
    );
    let root = adapter
        .open_working_state(asset(), &first)
        .unwrap()
        .unwrap();
    assert_eq!(
        root.schema(),
        adapter.persistence_descriptor().unwrap().working_schema
    );
    assert_eq!(root.encoded_size_upper_bound(), first.len());
    assert_eq!(root.encode(), first);
    assert!(root.referenced_assets().is_empty());
    assert!(
        !adapter
            .persistence_descriptor()
            .unwrap()
            .operations
            .contains(&"render_recipe.source_set")
    );
}

#[test]
fn recipe_reference_settings_camera_environment_history_and_cold_continue_match_full_reducer() {
    let adapter = RenderRecipeProjectAdapter::new();
    let mut root = open(asset(), &adapter.create_document(asset()).unwrap()).unwrap();
    for revision in 0..4 {
        let before = root.encode();
        let mut doc = adapter.decode(&before).unwrap();
        let action = match revision {
            0 => {
                doc.settings.output.exposure_ev = 1.75;
                request(
                    "settings",
                    serde_json::to_value(&doc.settings).unwrap(),
                    revision,
                )
            }
            1 => {
                doc.settings.camera.position = [2., 3., 5.];
                request(
                    "camera",
                    serde_json::to_value(&doc.settings.camera).unwrap(),
                    revision,
                )
            }
            2 => request(
                "environment",
                serde_json::to_value(RecipeEnvironment::Builtin {
                    profile: RecipeBuiltinEnvironment::NeutralStudio,
                })
                .unwrap(),
                revision,
            ),
            _ => {
                doc.settings.trace.max_bounces = 8;
                request(
                    "definition",
                    serde_json::to_value(doc.definition()).unwrap(),
                    revision,
                )
            }
        };
        let full = actions::apply(asset(), &before, revision, &action).unwrap();
        let edit = root
            .prepare_action(asset(), revision, &action)
            .unwrap()
            .unwrap();
        adapter
            .validate_persisted_delta(asset(), SCHEMA, &edit.delta)
            .unwrap();
        assert_eq!(edit.diff, full.diff);
        assert_eq!(edit.reverse_diff, full.reverse_diff);
        let next = root.transition(&edit.delta, false).unwrap();
        assert_eq!(next.encode(), full.bytes);
        let undo = next.transition(&edit.delta, true).unwrap();
        assert_eq!(undo.encode(), before);
        assert_eq!(
            undo.transition(&edit.delta, false).unwrap().encode(),
            full.bytes
        );
        root = open(asset(), &next.encode()).unwrap();
        assert_eq!(root.encode(), next.encode());
    }
    let actual = adapter.decode(&root.encode()).unwrap();
    assert_eq!(actual.source, RecipeSource::None);
    assert_eq!(actual.settings.output.exposure_ev, 1.75);
    assert_eq!(actual.settings.trace.max_bounces, 8);
}

#[test]
fn recipe_reference_noop_is_verified_ephemeral_and_origin_bits_are_not_lost() {
    let doc = RenderRecipeAsset::new();
    let root = open(asset(), &doc.encode().unwrap()).unwrap();
    let same = request("settings", serde_json::to_value(&doc.settings).unwrap(), 0);
    let noop = root.prepare_action(asset(), 0, &same).unwrap().unwrap();
    assert!(root.is_noop_action(asset(), 0, &same, &noop).unwrap());
    assert!(noop.diff.changes.is_empty());
    assert!(noop.reverse_diff.changes.is_empty());
    assert!(validate_persisted(asset(), SCHEMA, &noop.delta).is_err());
    assert!(root.transition(&noop.delta, false).is_err());
    let mut camera = doc.settings.camera.clone();
    camera.origin[0] = -0.0;
    let action = request("camera", serde_json::to_value(camera).unwrap(), 0);
    let edit = root.prepare_action(asset(), 0, &action).unwrap().unwrap();
    assert!(
        !edit.diff.changes.is_empty(),
        "origin is represented by exact hex strings in semantic snapshots"
    );
    let after = root.transition(&edit.delta, false).unwrap();
    assert_eq!(
        RenderRecipeAsset::decode(&after.encode())
            .unwrap()
            .settings
            .camera
            .origin[0]
            .to_bits(),
        (-0f64).to_bits()
    );
    assert_eq!(
        after.transition(&edit.delta, true).unwrap().encode(),
        root.encode()
    );
    let mut stale = same.clone();
    stale.expected_revision = Some(1);
    assert!(root.prepare_action(asset(), 0, &stale).is_err());
}

#[test]
fn recipe_reference_rejects_dependency_changes_wrong_scope_and_forged_delta_atomically() {
    let adapter = RenderRecipeProjectAdapter::new();
    let bytes = adapter.create_document(asset()).unwrap();
    let root = open(asset(), &bytes).unwrap();
    let mut doc = RenderRecipeAsset::new();
    doc.source = RecipeSource::Model {
        model: cell_3d::asset::AssetRef {
            asset: SequenceIdGenerator::new(806_300).generate(),
            revision: None,
        },
    };
    let linked = request(
        "definition",
        serde_json::to_value(doc.definition()).unwrap(),
        0,
    );
    assert!(root.prepare_action(asset(), 0, &linked).unwrap().is_none());
    assert!(!adapter.supports_incremental_action(&request(
        "source",
        serde_json::to_value(doc.source).unwrap(),
        0
    )));
    let mut settings = RenderRecipeAsset::new().settings;
    settings.output.exposure_ev = 2.;
    let action = request("settings", serde_json::to_value(&settings).unwrap(), 0);
    let edit = root.prepare_action(asset(), 0, &action).unwrap().unwrap();
    let mut forged = edit.delta.clone();
    let mut after = adapter
        .decode(forged["after"].as_str().unwrap().as_bytes())
        .unwrap();
    after.settings.output.exposure_ev = 3.;
    forged["after"] = String::from_utf8(after.encode().unwrap()).unwrap().into();
    assert!(root.transition(&forged, false).is_err());
    assert!(
        adapter
            .validate_persisted_delta(asset(), SCHEMA, &forged)
            .is_err()
    );
    let mut foreign = action.clone();
    foreign.target = actions::root_ref(SequenceIdGenerator::new(806_400).generate());
    assert!(root.prepare_action(asset(), 0, &foreign).is_err());
    settings.output.size[0] = 0;
    assert!(
        root.prepare_action(
            asset(),
            0,
            &request("settings", serde_json::to_value(&settings).unwrap(), 0)
        )
        .is_err()
    );
    assert_eq!(root.encode(), bytes);
}

/// Helper 的 None 必须来自正式准备回执，不能因本地比较同值而跳过写权限检查。
#[test]
fn recipe_prepare_helper_keeps_no_change_option_and_does_not_skip_authorization() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Port {
        manifest: db::ProjectManifest,
        author: ProjectAuthorDocument,
        catalog: db::ResourceCatalog,
        prepares: AtomicUsize,
        code: ProjectSessionErrorCode,
    }
    fn denied<T>(code: ProjectSessionErrorCode) -> Result<T, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            code,
            "recipe prepare test",
            "not used",
        ))
    }
    impl ProjectSessionQueryPort for Port {
        fn manifest(&self) -> &db::ProjectManifest {
            &self.manifest
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<cell_project::ProjectExplorerSnapshot, ProjectSessionPortError> {
            denied(ProjectSessionErrorCode::Unsupported)
        }
        fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
            Ok(Default::default())
        }
        fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
            Ok(self.catalog.clone())
        }
        fn read_author_document(
            &self,
            request: ProjectAuthorDocumentRequest,
            _: cell_storage::OperationContext,
        ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
            Box::pin(async move {
                assert_eq!(request.project, self.author.project);
                assert_eq!(request.asset, self.author.asset);
                assert_eq!(
                    request.expected_project_revision,
                    self.author.project_revision
                );
                Ok(self.author.clone())
            })
        }
    }
    impl ProjectSessionAdapterPort for Port {
        fn register_domain_adapter(
            &self,
            _: Arc<dyn ProjectDomainAdapter>,
        ) -> Result<(), ProjectSessionPortError> {
            denied(ProjectSessionErrorCode::Unsupported)
        }
        fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
            Ok(1)
        }
        fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
            Ok(vec![RENDER_RECIPE_SCHEMA.into()])
        }
    }
    impl ProjectSessionCommandPort for Port {
        fn execute_command(
            &self,
            _: ProjectCommand,
            _: String,
        ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
            Box::pin(async { denied(ProjectSessionErrorCode::ReadOnly) })
        }
        fn prepare_command(
            &self,
            _: ProjectCommand,
            _: String,
            _: ProjectRevision,
        ) -> ProjectSessionFuture<'_, ProjectPreparedCommand> {
            self.prepares.fetch_add(1, Ordering::Relaxed);
            Box::pin(async move {
                Err(ProjectSessionPortError::new(
                    self.code,
                    "prepare recipe",
                    if self.code == ProjectSessionErrorCode::InvalidRequest {
                        actions::NO_CHANGE
                    } else {
                        "readonly"
                    },
                ))
            })
        }
    }
    impl ProjectSessionExternalPort for Port {
        fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
            Box::pin(async { denied(ProjectSessionErrorCode::Unsupported) })
        }
    }
    let project = SequenceIdGenerator::new(806_500).generate();
    let manifest = db::ProjectManifest::new(project, "Recipe helper contract");
    let mut catalog = db::ResourceCatalog::new(project, "Recipe helper contract");
    catalog.assets.insert(
        asset(),
        db::AssetRecord {
            id: asset(),
            kind: render_recipe_asset_kind(),
            path: db::AssetPath::new("Recipe.cellrenderrecipe").unwrap(),
            display_name: "Recipe".into(),
            tags: Default::default(),
            current_revision: None,
            created_at: manifest.created_at,
            updated_at: manifest.updated_at,
        },
    );
    let mut port = Port {
        manifest,
        catalog,
        prepares: AtomicUsize::new(0),
        code: ProjectSessionErrorCode::ReadOnly,
        author: ProjectAuthorDocument {
            project,
            project_revision: ProjectRevision::INITIAL,
            asset: asset(),
            saved_revision: None,
            document: ProjectWorkingCopy {
                domain: RENDER_RECIPE_SCHEMA.into(),
                revision: 0,
                bytes: RenderRecipeAsset::new().encode().unwrap().into(),
                dirty: false,
            },
            references: Vec::new(),
        },
    };
    let same = request(
        "settings",
        serde_json::to_value(RenderRecipeAsset::new().settings).unwrap(),
        0,
    );
    let denied = pollster::block_on(RenderRecipeProjectAdapter::prepare_render_recipe_action(
        &port,
        project,
        asset(),
        ProjectRevision::INITIAL,
        same.clone(),
        "Same recipe".into(),
        Default::default(),
    ));
    assert_eq!(
        denied.err().unwrap().code(),
        ProjectSessionErrorCode::ReadOnly
    );
    assert_eq!(port.prepares.load(Ordering::Relaxed), 1);
    port.code = ProjectSessionErrorCode::InvalidRequest;
    let no_change = pollster::block_on(RenderRecipeProjectAdapter::prepare_render_recipe_action(
        &port,
        project,
        asset(),
        ProjectRevision::INITIAL,
        same,
        "Same recipe".into(),
        Default::default(),
    ))
    .unwrap();
    assert!(no_change.is_none());
    assert_eq!(port.prepares.load(Ordering::Relaxed), 2);
}
