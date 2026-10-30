//! 实际Memory CAS的解析复用边界；不冒充领域作者或GUI验收。
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::{MemoryStorage, OperationContext, Storage};
fn project() -> db::ProjectId {
    SequenceIdGenerator::new(0xc01d).generate()
}
fn fixture() -> (MemoryStorage, ObjectBatch, ObjectRef) {
    let storage = MemoryStorage::default();
    let mut pending = ObjectBatch::default();
    let reference = pending
        .put(
            project(),
            Role::Catalog,
            &db::ResourceCatalog::new(project(), "cold-catalog"),
            &mut Budget::cold(),
        )
        .unwrap();
    (storage, pending, reference)
}
#[test]
fn cold_catalog_same_state_parsed_arc_still_fresh_reads_and_uses_original_miss_fee() {
    pollster::block_on(async {
        let (storage, pending, reference) = fixture();
        pending
            .persist(&storage, &mut Budget::cold())
            .await
            .unwrap();
        let mut cache = ColdCatalogs::default();
        let mut miss = Budget::cold();
        let first = read(
            &storage,
            &ObjectBatch::default(),
            project(),
            &reference,
            Some(&mut cache),
            &mut miss,
        )
        .await
        .unwrap()
        .into_arc(&mut miss)
        .unwrap();
        let mut hit = Budget::cold();
        let second = read(
            &storage,
            &ObjectBatch::default(),
            project(),
            &reference,
            Some(&mut cache),
            &mut hit,
        )
        .await
        .unwrap()
        .into_arc(&mut hit)
        .unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(cache.entries.len(), 1);
        let start = Budget::cold().remaining_allowance();
        assert_eq!(start.visits - hit.remaining_allowance().visits, 1);
        assert_eq!(
            start.logical_io - hit.remaining_allowance().logical_io,
            reference.length
        );
        assert!(
            hit.remaining_allowance().resident > miss.remaining_allowance().resident,
            "only repeated parsed ownership/native fee is omitted; physical IO remains"
        );
        let mut original = Budget::cold();
        let uncached = read(
            &storage,
            &ObjectBatch::default(),
            project(),
            &reference,
            None,
            &mut original,
        )
        .await
        .unwrap()
        .into_arc(&mut original)
        .unwrap();
        assert_eq!(*uncached, *first);
        assert!(!Arc::ptr_eq(&uncached, &first));
    });
}
#[test]
fn cold_catalog_missing_corrupt_cas_and_wrong_pending_never_use_ram_as_bytes() {
    pollster::block_on(async {
        let (storage, pending, reference) = fixture();
        pending
            .persist(&storage, &mut Budget::cold())
            .await
            .unwrap();
        let mut cache = ColdCatalogs::default();
        read(
            &storage,
            &ObjectBatch::default(),
            project(),
            &reference,
            Some(&mut cache),
            &mut Budget::cold(),
        )
        .await
        .unwrap();
        let path = crate::publication::resource_object_path(reference.digest).unwrap();
        let original = storage.read(&path, &OperationContext::default()).unwrap();
        storage.remove(&path).unwrap();
        assert!(
            read(
                &storage,
                &ObjectBatch::default(),
                project(),
                &reference,
                Some(&mut cache),
                &mut Budget::cold()
            )
            .await
            .is_err()
        );
        storage
            .write_atomic(&path, &original, &OperationContext::default())
            .unwrap();
        let mut corrupt = original.clone();
        corrupt[0] ^= 1;
        storage
            .write_atomic(&path, &corrupt, &OperationContext::default())
            .unwrap();
        assert!(
            read(
                &storage,
                &ObjectBatch::default(),
                project(),
                &reference,
                Some(&mut cache),
                &mut Budget::cold()
            )
            .await
            .is_err()
        );
        storage
            .write_atomic(&path, &original, &OperationContext::default())
            .unwrap();
        let mut wrong_pending = pending.clone();
        wrong_pending
            .objects
            .insert(reference.digest, Arc::from(corrupt));
        assert!(
            read(
                &storage,
                &wrong_pending,
                project(),
                &reference,
                Some(&mut cache),
                &mut Budget::cold()
            )
            .await
            .is_err()
        );
        assert_eq!(
            storage.read(&path, &OperationContext::default()).unwrap(),
            original
        );
    });
}
#[test]
fn cold_catalog_complete_ref_project_and_capacity_budget_remain_mandatory() {
    pollster::block_on(async {
        let (storage, pending, reference) = fixture();
        let mut cache = ColdCatalogs::default();
        read(
            &storage,
            &pending,
            project(),
            &reference,
            Some(&mut cache),
            &mut Budget::cold(),
        )
        .await
        .unwrap();
        for field in 0..5 {
            let mut wrong = reference.clone();
            match field {
                0 => wrong.length += 1,
                1 => wrong.version += 1,
                2 => wrong.role = Role::Settings,
                3 => wrong.project = SequenceIdGenerator::new(0xc02d).generate(),
                4 => wrong.digest = db::BlobId::for_bytes(b"other-Catalog"),
                _ => unreachable!(),
            }
            assert!(
                read(
                    &storage,
                    &pending,
                    project(),
                    &wrong,
                    Some(&mut cache),
                    &mut Budget::cold()
                )
                .await
                .is_err(),
                "complete Ref field {field}"
            );
        }
        let other_project = SequenceIdGenerator::new(0xc04d).generate();
        let other_catalog = db::ResourceCatalog::new(other_project, "other-project");
        let mut foreign_pending = ObjectBatch::default();
        let foreign_ref = foreign_pending
            .put(
                other_project,
                Role::Catalog,
                &other_catalog,
                &mut Budget::cold(),
            )
            .unwrap();
        assert!(
            read(
                &storage,
                &foreign_pending,
                other_project,
                &foreign_ref,
                Some(&mut cache),
                &mut Budget::cold()
            )
            .await
            .is_err(),
            "one Cold Images cache cannot mix otherwise valid foreign projects"
        );
        let mut fresh = ColdCatalogs::default();
        let mut owner = Budget::cold();
        let mut none = owner
            .take_allowance(100, 1 << 20, 1 << 20, 1 << 20, 0)
            .unwrap();
        assert!(
            read(
                &storage,
                &pending,
                project(),
                &reference,
                Some(&mut fresh),
                &mut none
            )
            .await
            .is_err()
        );
        assert!(fresh.entries.is_empty());
        assert_eq!(
            fresh.entries.capacity(),
            0,
            "failed native admission precedes cache allocation"
        );
    });
}
#[test]
fn cold_catalog_cache_does_not_excuse_current_source_settings_or_metadata_mismatch() {
    pollster::block_on(async {
        let storage = MemoryStorage::default();
        let mut pending = ObjectBatch::default();
        let mut b = Budget::cold();
        let settings = db::ProjectSettings {
            name: "cold-catalog".into(),
            author: String::new(),
            description: String::new(),
            version: String::new(),
            icon: "cube".into(),
            raytracing_enabled: false,
            main: None,
        };
        let mut catalog = db::ResourceCatalog::new(project(), "cold-catalog");
        catalog.project_metadata = Some(settings.metadata());
        let catalog_ref = pending
            .put(project(), Role::Catalog, &catalog, &mut b)
            .unwrap();
        let settings_ref = pending
            .put(project(), Role::Settings, &settings, &mut b)
            .unwrap();
        let folders = pending
            .put(
                project(),
                Role::Folders,
                &Folders { paths: Vec::new() },
                &mut b,
            )
            .unwrap();
        let archive = pending
            .put(
                project(),
                Role::ResourceArchive,
                &ResourceArchive {
                    entries: Vec::new(),
                },
                &mut b,
            )
            .unwrap();
        // History不是本primitive的消费对象；它仍是实际canonical Envelope，不能冒称完整cold open。
        let history = pending
            .put(
                project(),
                Role::HistoryRoot,
                &serde_json::json!({"scope":"source-only"}),
                &mut b,
            )
            .unwrap();
        let cursor = crate::ProjectEditCursor {
            session: SequenceIdGenerator::new(0xc03d).generate(),
            seq: 0,
        };
        let empty = IndexRoot {
            tree: None,
            count: 0,
        };
        let mut header = StateRoot {
            catalog: catalog_ref.clone(),
            selected_resource_catalog: catalog_ref,
            settings: settings_ref,
            selected_settings: None,
            folders: Some(folders.clone()),
            selected_folders: Some(folders),
            archive: archive.clone(),
            selected_archive: archive,
            author: empty.clone(),
            saved: empty.clone(),
            images: empty.clone(),
            results: empty,
            history,
            cursor,
            saved_through: cursor,
            expired_result_snapshots_through: 0,
        };
        let reference = pending
            .put(project(), Role::StateRoot, &header, &mut b)
            .unwrap();
        let witness = FrozenResourceSource {
            source: reference,
            header: header.clone(),
            author: Vec::new(),
            saved: Vec::new(),
            related_images: Vec::new(),
        };
        let mut cache = ColdCatalogs::default();
        let cold_source = super::super::super::save_witness::verify_resource_source_with_catalogs(
            &storage,
            &pending,
            project(),
            &witness,
            Some(&mut cache),
            &mut b,
        )
        .await
        .unwrap();
        assert_eq!(cache.entries.len(), 1);
        assert_eq!(
            cold_source.selected_layer.as_ref().unwrap().as_ref(),
            cold_source.catalog.as_ref(),
            "this empty source's already-computed exact projection is moved into the Cold carrier"
        );
        let original_source = super::super::super::save_witness::verify_resource_source(
            &storage,
            &pending,
            project(),
            &witness,
            &mut b,
        )
        .await
        .unwrap();
        assert!(
            original_source.selected_layer.is_none(),
            "default/uncached source verification does not retain the new Cold carrier"
        );
        let mut wrong_settings = settings;
        wrong_settings.name = "other-current-name".into();
        header.settings = pending
            .put(project(), Role::Settings, &wrong_settings, &mut b)
            .unwrap();
        let changed = FrozenResourceSource {
            source: pending
                .put(project(), Role::StateRoot, &header, &mut b)
                .unwrap(),
            header,
            author: Vec::new(),
            saved: Vec::new(),
            related_images: Vec::new(),
        };
        let error = super::super::super::save_witness::verify_resource_source_with_catalogs(
            &storage,
            &pending,
            project(),
            &changed,
            Some(&mut cache),
            &mut b,
        )
        .await
        .err()
        .unwrap();
        assert!(
            error
                .message
                .contains("frozen source complete Settings metadata"),
            "{error:?}"
        );
    });
}

fn validation_fixture() -> db::ResourceCatalog {
    let mut ids = SequenceIdGenerator::new(0xc060);
    let mut c = db::ResourceCatalog::new(project(), "validation");
    c.project_metadata = Some(db::ProjectSettingsMetadata {
        author: "author".into(),
        description: "description".into(),
        version: "v1".into(),
        icon: "cube".into(),
        raytracing_enabled: false,
    });
    let mut owners = Vec::new();
    for i in 0..32 {
        let owner = ids.generate();
        owners.push(owner);
        c.assets.insert(
            owner,
            db::AssetRecord {
                id: owner,
                kind: db::AssetKind::Binary,
                path: db::AssetPath::new(format!("{}/{i:03}.bin", "p".repeat(900))).unwrap(),
                display_name: "asset".into(),
                tags: Default::default(),
                current_revision: None,
                created_at: c.created_at,
                updated_at: c.updated_at,
            },
        );
    }
    let mut parent = None;
    for _ in 0..64 {
        let revision = ids.generate();
        c.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: owners[0],
                parent,
                author: ids.generate(),
                created_at: c.created_at,
                message: "not-read-by-validator".into(),
                blobs: (0..4)
                    .map(|i| db::BlobReference {
                        role: format!("{i}-{}", "role".repeat(200)),
                        blob: db::BlobId::for_bytes(b"body"),
                        len: 4,
                    })
                    .collect(),
            },
        );
        parent = Some(revision);
    }
    c.assets.get_mut(&owners[0]).unwrap().current_revision = parent;
    let checkpoint = ids.generate();
    c.checkpoints.insert(
        checkpoint,
        db::ProjectCheckpoint {
            id: checkpoint,
            created_at: c.created_at,
            author: ids.generate(),
            message: "checkpoint".into(),
            revisions: std::collections::BTreeMap::from([(owners[0], parent.unwrap())]),
        },
    );
    c.dependencies.push(db::DependencyEdge {
        source: owners[1],
        target: owners[0],
        pinned_revision: parent,
        role: "depends".repeat(100),
    });
    c
}
#[test]
fn cold_catalog_validation_fee_covers_long_paths_roles_ancestry_and_exact_string_multiplicities() {
    let base = validation_fixture();
    db::validate_catalog(&base).unwrap();
    let measure =
        |c: &db::ResourceCatalog| ValidationFee::measure(c, 1 << 20, &mut Budget::cold()).unwrap();
    let initial = measure(&base);
    let mut changed = base.clone();
    changed.project_name.push_str(&"n".repeat(100));
    assert_eq!(
        measure(&changed).native - initial.native,
        100,
        "name cloned once"
    );
    for field in 0..4 {
        let mut changed = base.clone();
        let m = changed.project_metadata.as_mut().unwrap();
        let value = match field {
            0 => &mut m.author,
            1 => &mut m.description,
            2 => &mut m.version,
            _ => &mut m.icon,
        };
        value.push_str(&"x".repeat(100));
        assert_eq!(
            measure(&changed).native - initial.native,
            200,
            "metadata String is cloned twice, including ProjectSettings::metadata: {field}"
        );
    }
    let mut shorter = base.clone();
    shorter.revisions.clear();
    shorter.checkpoints.clear();
    shorter.dependencies.clear();
    for asset in shorter.assets.values_mut() {
        asset.current_revision = None;
    }
    assert!(
        measure(&shorter).native < initial.native,
        "complete+all temporary visiting/roles/edges nodes are charged"
    );
    let mut roleless = base.clone();
    for revision in roleless.revisions.values_mut() {
        revision.blobs.clear();
    }
    assert!(
        measure(&roleless).native < initial.native,
        "borrowed role keys still allocate their BTree nodes"
    );
    let mut short_paths = base.clone();
    for (i, asset) in short_paths.assets.values_mut().enumerate() {
        asset.path = db::AssetPath::new(format!("{i}.bin")).unwrap();
    }
    assert!(
        measure(&short_paths).native < initial.native,
        "temporary AssetPath plus active paths copies are retained in the upper"
    );
    let mut long_roles = base.clone();
    for revision in long_roles.revisions.values_mut() {
        for blob in &mut revision.blobs {
            blob.role.push_str(&"z".repeat(100));
        }
    }
    let mut low_wire = Budget::cold();
    let a = ValidationFee::measure(&base, 1, &mut low_wire).unwrap();
    let b = ValidationFee::measure(&long_roles, 1, &mut low_wire).unwrap();
    assert_eq!(
        a.native, b.native,
        "roles are borrowed String keys, not cloned role payloads"
    );
    assert!(
        b.work > a.work,
        "actual role comparisons still pay their byte work"
    );
    let mut body_text = base.clone();
    body_text
        .revisions
        .values_mut()
        .next()
        .unwrap()
        .message
        .push_str(&"m".repeat(1000));
    assert_eq!(
        measure(&body_text).native,
        initial.native,
        "validator fee is not an arbitrary whole-Catalog clone"
    );
}
#[test]
fn cold_catalog_shared_validation_rejects_each_insufficient_axis_before_db_validator() {
    let mut invalid = validation_fixture();
    let fee = ValidationFee::measure(&invalid, 1 << 20, &mut Budget::cold()).unwrap();
    invalid.schema_version = 0; // DB validator would return UnsupportedSchema if reached.
    for axis in 0..3 {
        let mut allowance = [fee.work, fee.native, fee.native];
        allowance[axis] = 0;
        let mut owner = Budget::cold();
        let mut b = owner
            .take_allowance(0, 0, allowance[0], allowance[1], allowance[2])
            .unwrap();
        let shared = CatalogRead::Shared(Arc::new(invalid.clone()), fee);
        let error = shared.validate(&mut b).unwrap_err();
        assert_eq!(
            error.code,
            crate::ProjectErrorCode::BudgetExceeded,
            "axis {axis} must stop before the unsupported schema validator: {error:?}"
        );
        assert!(!error.message.contains("UnsupportedSchema"));
    }
    let mut enough = Budget::cold();
    let shared = CatalogRead::Shared(Arc::new(invalid), fee);
    let error = shared.validate(&mut enough).unwrap_err();
    assert_ne!(
        error.code,
        crate::ProjectErrorCode::BudgetExceeded,
        "with admitted fee the original DB validator still executes"
    );
}

#[test]
fn cold_catalog_fresh_settings_fee_uses_current_strings_and_precedes_each_current_check() {
    let settings = db::ProjectSettings {
        name: "same-name".into(),
        author: "a".repeat(240),
        description: "d".repeat(16_000),
        version: "v".repeat(100),
        icon: "cube".into(),
        raytracing_enabled: false,
        main: None,
    };
    let mut catalog = db::ResourceCatalog::new(project(), "same-name");
    catalog.project_metadata = Some(db::ProjectSettingsMetadata {
        author: String::new(),
        description: String::new(),
        version: String::new(),
        icon: "cube".into(),
        raytracing_enabled: false,
    });
    let validation = settings_fee(&settings, None).unwrap();
    let comparison = settings_fee(&settings, Some(&catalog)).unwrap();
    assert!(
        validation.native > 16_000 && comparison.native > 16_000,
        "fresh Settings cannot borrow the old short Catalog's validation allocation bound"
    );
    let mut invalid = settings.clone();
    invalid.name = "\0".into();
    let invalid_fee = settings_fee(&invalid, None).unwrap();
    for (mode, fee) in [(0, invalid_fee), (1, comparison)] {
        for axis in 0..3 {
            let mut allowance = [fee.work, fee.native, fee.native];
            allowance[axis] = 0;
            let mut owner = Budget::cold();
            let mut b = owner
                .take_allowance(0, 0, allowance[0], allowance[1], allowance[2])
                .unwrap();
            let error = if mode == 0 {
                validate_settings(&invalid, &mut b).unwrap_err()
            } else {
                validate_settings_metadata(&settings, &catalog, &mut b).unwrap_err()
            };
            assert_eq!(
                error.code,
                crate::ProjectErrorCode::BudgetExceeded,
                "mode {mode} axis {axis}: stop before invalid current Settings/metadata comparison"
            );
        }
    }
    assert_ne!(
        validate_settings(&invalid, &mut Budget::cold())
            .unwrap_err()
            .code,
        crate::ProjectErrorCode::BudgetExceeded
    );
    assert_ne!(
        validate_settings_metadata(&settings, &catalog, &mut Budget::cold())
            .unwrap_err()
            .code,
        crate::ProjectErrorCode::BudgetExceeded
    );
    validate_settings(&settings, &mut Budget::cold()).unwrap();
}
