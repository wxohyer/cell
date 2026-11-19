//! Production writer, an independent cold preview and its short uncovered edit tail.
use super::*;

#[test]
fn saved_open_preview_binds_publication_even_when_author_body_has_changed() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let project = f.session.state.catalog.project_id;
        let asset = f.a;
        f.session
            .register_entrypoint_policy(ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: vec![AssetKind::Binary],
            })
            .unwrap();
        accept(
            &mut f,
            ProjectCommand::SetEntrypoint {
                role: "main".into(),
                asset: Some(asset),
            },
        )
        .await;
        let save = request(&f, ProjectCommand::SaveAll);
        let saved = f
            .session
            .save_all_in_session(&save.command, save.expected)
            .await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{saved:?}"
        );
        let edit = f.request(asset, 9).await;
        f.accept(&edit).await;
        f.session.flush_recovery().await.unwrap();
        let head = f.session.reference.as_ref().unwrap().head.head.clone();
        assert!(head.root_view.last_sequence > head.root_view.covered_sequence);
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(f._temp.path().join("user"));
        let locator = ProjectLocator::DesktopPath(f.root.clone());
        assert!(
            provider
                .read_saved_open_preview(locator.clone())
                .await
                .is_err(),
            "live writer"
        );
        let revision = f.session.state.catalog.assets[&asset]
            .current_revision
            .unwrap();
        let publication = f.session.revision();
        drop(f.session);
        let preview = provider
            .read_saved_open_preview(locator.clone())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (preview.project, preview.asset, preview.revision),
            (project, asset, revision)
        );
        assert_eq!(preview.publication_generation, publication.value());
        assert_eq!(preview.bytes, Body::initial(asset).encode());
        assert_eq!(preview.content, BlobId::for_bytes(&preview.bytes));
        assert_eq!(preview.path.as_str(), "A.bin");
        preview.recheck().unwrap();

        // Same length, different bytes at the exact digest path: no replacement or repair.
        let path = crate::publication::resource_object_path(preview.content).unwrap();
        let raw = f.root.join(path.path());
        let original = std::fs::read(&raw).unwrap();
        std::fs::write(&raw, vec![0; original.len()]).unwrap();
        assert!(
            provider
                .read_saved_open_preview(locator.clone())
                .await
                .is_err()
        );
        assert_eq!(std::fs::read(&raw).unwrap(), vec![0; original.len()]);
        std::fs::write(&raw, original).unwrap();

        let head_path = f.root.join(crate::publication::PROJECT_HEAD_PATH);
        let original = std::fs::read(&head_path).unwrap();
        // A structurally identical ordinary frame selecting another author policy
        // cannot use the old publication's grant, even when all new CAS hashes match.
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, &f.root)
            .build()
            .unwrap();
        let mut budget = refs::Budget::cold();
        let mut objects = refs::ObjectBatch::default();
        let mut frame: refs::WalFrame = refs::read_mixed(
            &storage,
            &objects,
            head.root_view.wal_tip.as_ref().unwrap(),
            project,
            refs::Role::WalFrame,
            &mut budget,
        )
        .await
        .unwrap();
        let mut target: refs::StateRoot = refs::read_mixed(
            &storage,
            &objects,
            &frame.state,
            project,
            refs::Role::StateRoot,
            &mut budget,
        )
        .await
        .unwrap();
        let mut catalog: db::ResourceCatalog = refs::read_mixed(
            &storage,
            &objects,
            &target.catalog,
            project,
            refs::Role::Catalog,
            &mut budget,
        )
        .await
        .unwrap();
        catalog.policies = Default::default();
        target.catalog = objects
            .put(project, refs::Role::Catalog, &catalog, &mut budget)
            .unwrap();
        frame.state = objects
            .put(project, refs::Role::StateRoot, &target, &mut budget)
            .unwrap();
        let mut denied = head.clone();
        denied.root_view.wal_tip = Some(
            objects
                .put(project, refs::Role::WalFrame, &frame, &mut budget)
                .unwrap(),
        );
        objects.persist(&storage, &mut budget).await.unwrap();
        std::fs::write(&head_path, serde_json::to_vec(&denied).unwrap()).unwrap();
        assert!(
            provider
                .read_saved_open_preview(locator.clone())
                .await
                .unwrap()
                .is_none()
        );
        let mut changed = head;
        changed.storage_generation += 1;
        std::fs::write(&head_path, serde_json::to_vec(&changed).unwrap()).unwrap();
        assert!(preview.recheck().is_err());
        std::fs::write(&head_path, original).unwrap();
        preview.recheck().unwrap();
        std::fs::rename(&f.root, f.root.with_extension("moved")).unwrap();
        assert!(preview.recheck().is_err());
    });
}

#[test]
fn saved_open_preview_honors_project_and_asset_denials_in_a_current_publication() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let owner = f.a;
        let project = f.session.state.catalog.project_id;
        for capability in ["project.view", "asset.view"] {
            let root = f._temp.path().join(format!("{capability}.cell"));
            let workspace = db::ProjectWorkspace::create(
                &root,
                db::ProjectManifest::new(project, &f.session.state.catalog.project_name),
            )
            .unwrap();
            let lease = ProjectWriteLease::acquire(workspace.layout(), project).unwrap();
            let storage = DesktopFsStorage::builder()
                .mount(StorageScheme::Project, &root)
                .build()
                .unwrap();
            let mut state = f.session.state.clone();
            state.entrypoints.insert("main".into(), owner);
            let scope = if capability == "asset.view" {
                db::asset_scope(&state.catalog, owner)
            } else {
                db::project_scope(&state.catalog)
            }
            .unwrap();
            state
                .catalog
                .policies
                .insert(cell_permission::PolicyRule::new(
                    SystemIdGenerator.generate(),
                    SubjectSelector::Principal(f.principal.principal()),
                    capability.parse().unwrap(),
                    scope,
                    Effect::Deny,
                ))
                .unwrap();
            let settings = crate::settings::current_settings(&state);
            let created = ProjectResourceSession::create_with_domains(
                storage,
                state,
                settings,
                SystemIdGenerator,
                db::HistoryLimits::default(),
                vec![Arc::new(Adapter)],
                f.principal.clone(),
                ProjectReferenceWriterGuard::native(Arc::new(Mutex::new(lease))),
            )
            .await
            .unwrap();
            drop(created);
            let provider = DesktopProjectStoreProvider::new();
            match provider
                .read_saved_open_preview(ProjectLocator::DesktopPath(root))
                .await
            {
                Err(error) => assert_eq!(error.code(), ProjectStoreErrorCode::PermissionDenied),
                Ok(_) => panic!("preview must reject {capability}"),
            }
        }
    });
}
