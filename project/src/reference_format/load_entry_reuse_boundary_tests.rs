//! 纯资格边界：此合成上下文仅调用只读gate，不作为域/作者/CAS语义证明。
//! 真实samejob复用及物理CAS否证由独立integration_tests执行。
use super::*;
use cell_id::{CellId, TypedCellId};
fn id(byte: u8) -> CellId {
    CellId::from_bytes([byte; 16]).unwrap()
}
fn project() -> db::ProjectId {
    db::ProjectId::from_raw(id(11))
}
fn r(role: Role, bytes: &[u8]) -> ObjectRef {
    ObjectRef {
        role,
        version: VERSION,
        project: project(),
        digest: BlobId::for_bytes(bytes),
        length: bytes.len() as u64,
    }
}
fn index_root() -> IndexRoot {
    IndexRoot {
        tree: None,
        count: 0,
    }
}
fn root() -> StateRoot {
    let cursor = crate::ProjectEditCursor {
        session: crate::ProjectEditSessionId::from_raw(id(12)),
        seq: 0,
    };
    StateRoot {
        selected_resource_catalog: r(Role::Catalog, b"selected-catalog"),
        archive: r(Role::ResourceArchive, b"archive"),
        selected_archive: r(Role::ResourceArchive, b"selected-archive"),
        folders: Some(r(Role::Folders, b"folders")),
        selected_folders: Some(r(Role::Folders, b"selected-folders")),
        selected_settings: Some(r(Role::Settings, b"selected-settings")),
        expired_result_snapshots_through: 0,
        author: index_root(),
        saved: index_root(),
        images: index_root(),
        results: index_root(),
        history: r(Role::HistoryRoot, b"history"),
        catalog: r(Role::Catalog, b"catalog"),
        settings: r(Role::Settings, b"settings"),
        cursor,
        saved_through: cursor,
    }
}
struct RegistryAdapter;
impl ProjectDomainAdapter for RegistryAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.reuse".parse().unwrap()
    }
    fn supports(&self, _: &db::AssetKind) -> bool {
        false
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>> {
        Err(invalid("not an author fixture"))
    }
    fn validate_document(&self, _: &[u8]) -> Result<()> {
        Err(invalid("not an author fixture"))
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult> {
        Err(invalid("not an author fixture"))
    }
}
fn before(domains: Vec<Arc<dyn ProjectDomainAdapter>>) -> ValidatedState {
    let root = root();
    let catalog = Arc::new(db::ResourceCatalog::new(project(), "context only"));
    let state = ProjectResourceState::new(catalog.as_ref().clone(), BTreeMap::new()).unwrap();
    let settings = db::ProjectSettings {
        name: "context only".into(),
        author: String::new(),
        description: String::new(),
        version: String::new(),
        icon: "cube".into(),
        raytracing_enabled: false,
        main: None,
    };
    let mut b = Budget::cold();
    let required = RequiredCollector::new(project(), None, &mut b)
        .unwrap()
        .finish(&mut b)
        .unwrap();
    ValidatedState {
        required,
        coverage: None,
        reference: r(Role::StateRoot, b"source"),
        publication: r(Role::PublishedCommit, b"publication"),
        generation: 7,
        root: root.clone(),
        catalog_value: catalog.clone(),
        selected_resource_catalog_ref: root.selected_resource_catalog.clone(),
        selected_resource_catalog_value: catalog,
        archive_value: Arc::new(ResourceArchive {
            entries: Vec::new(),
        }),
        selected_archive_value: Arc::new(ResourceArchive {
            entries: Vec::new(),
        }),
        folders_value: Arc::new(Folders { paths: Vec::new() }),
        selected_folders_value: Arc::new(Folders { paths: Vec::new() }),
        selected_settings_value: Arc::new(settings.clone()),
        state,
        settings,
        folders: root.folders.clone().unwrap(),
        selected_folders: root.selected_folders.clone().unwrap(),
        author: Index::default(),
        saved: Index::default(),
        images: Index::default(),
        results: Index::default(),
        result_ledger: QuotaSet::default(),
        result_fact_ledger: QuotaSet::default(),
        result_facts: Vec::new(),
        history_ledger: HistoryLedger::default(),
        history_baseline: BTreeMap::new(),
        owners: BTreeMap::new(),
        selections: BTreeMap::new(),
        history: db::OperationHistory::new(db::HistoryLimits::default()),
        causes: Default::default(),
        resolved_images: Arc::new(BTreeMap::new()),
        exact_profiles: Vec::new(),
        domain_registry: domains,
        save_receipts: Arc::new(BTreeMap::new()),
        receipts: Vec::new(),
    }
}
fn frame(before: &ValidatedState) -> WalFrame {
    WalFrame {
        save: None,
        source: before.reference.clone(),
        entry: None,
        new_objects: Vec::new(),
        epoch: before.root.cursor.session,
        sequence: 1,
        previous: None,
        command_id: crate::ProjectCommandId::from_raw(id(13)),
        binding: BlobId::for_bytes(b"input"),
        kind: WalKind::Execute,
        from: before.root.cursor,
        to: crate::ProjectEditCursor {
            session: before.root.cursor.session,
            seq: 1,
        },
        state: r(Role::StateRoot, b"target"),
        terminal: r(Role::TerminalResult, b"terminal"),
    }
}
#[test]
fn reuse_context_metadata_saved_publication_and_source_changes_fall_back() {
    let domains: Vec<Arc<dyn ProjectDomainAdapter>> = vec![Arc::new(RegistryAdapter)];
    let before = before(domains.clone());
    let f = frame(&before);
    let images = Index::default();
    let allowed = |root: &StateRoot,
                   publication: &ObjectRef,
                   generation: u64,
                   frame: &WalFrame,
                   domains: &[Arc<dyn ProjectDomainAdapter>]| {
        EntryReuse::new(
            &before,
            frame,
            root,
            publication,
            generation,
            domains,
            &images,
            &mut Budget::cold(),
        )
        .unwrap()
        .is_some()
    };
    assert!(allowed(&before.root, &before.publication, 7, &f, &domains));
    for field in 0..12 {
        let mut changed = before.root.clone();
        match field {
            0 => changed.catalog = r(Role::Catalog, b"new-catalog"),
            1 => changed.selected_resource_catalog = r(Role::Catalog, b"new-selected-catalog"),
            2 => changed.settings = r(Role::Settings, b"new-settings"),
            3 => changed.selected_settings = Some(r(Role::Settings, b"new-selected-settings")),
            4 => changed.folders = Some(r(Role::Folders, b"new-folders")),
            5 => changed.selected_folders = Some(r(Role::Folders, b"new-selected-folders")),
            6 => changed.archive = r(Role::ResourceArchive, b"new-archive"),
            7 => changed.selected_archive = r(Role::ResourceArchive, b"new-selected-archive"),
            8 => {
                changed.saved = IndexRoot {
                    tree: Some(r(Role::IndexNode, b"new-saved")),
                    count: 1,
                }
            }
            9 => changed.saved_through.seq += 1,
            10 => changed.cursor.session = crate::ProjectEditSessionId::from_raw(id(14)),
            11 => changed.expired_result_snapshots_through += 1,
            _ => unreachable!(),
        }
        assert!(
            !allowed(&changed, &before.publication, 7, &f, &domains),
            "field={field}"
        );
    }
    assert!(!allowed(
        &before.root,
        &r(Role::PublishedCommit, b"other-publication"),
        7,
        &f,
        &domains
    ));
    assert!(!allowed(&before.root, &before.publication, 8, &f, &domains));
    let registry: Vec<Arc<dyn ProjectDomainAdapter>> = vec![Arc::new(RegistryAdapter)];
    assert!(
        !allowed(&before.root, &before.publication, 7, &f, &registry),
        "equal domain names are not registry identity"
    );
    let mut changed = f.clone();
    changed.source.length += 1;
    assert!(!allowed(
        &before.root,
        &before.publication,
        7,
        &changed,
        &domains
    ));
    changed = f.clone();
    changed.kind = WalKind::Save;
    assert!(!allowed(
        &before.root,
        &before.publication,
        7,
        &changed,
        &domains
    ));
}
#[test]
fn reuse_context_old_image_mapping_requires_every_complete_reference() {
    let domains: Vec<Arc<dyn ProjectDomainAdapter>> = vec![Arc::new(RegistryAdapter)];
    let mut before = before(domains.clone());
    let image_id = ImageId::from_raw(id(15));
    let reference = r(Role::Image, b"old-image");
    before.images = before
        .images
        .put(image_id.to_string(), reference.clone(), &mut Budget::cold())
        .unwrap();
    let f = frame(&before);
    let accepted = |images: &Index| {
        EntryReuse::new(
            &before,
            &f,
            &before.root,
            &before.publication,
            7,
            &domains,
            images,
            &mut Budget::cold(),
        )
        .unwrap()
        .is_some()
    };
    assert!(accepted(&before.images));
    let extended = before
        .images
        .put(
            ImageId::from_raw(id(16)).to_string(),
            r(Role::Image, b"new-image"),
            &mut Budget::cold(),
        )
        .unwrap();
    assert!(accepted(&extended));
    assert!(!accepted(&Index::default()));
    for field in 0..5 {
        let mut changed = reference.clone();
        match field {
            0 => changed.length += 1,
            1 => changed.version += 1,
            2 => changed.role = Role::RawBody,
            3 => changed.project = db::ProjectId::from_raw(id(17)),
            4 => changed.digest = BlobId::for_bytes(b"different"),
            _ => unreachable!(),
        }
        let index = Index::default()
            .put(image_id.to_string(), changed, &mut Budget::cold())
            .unwrap();
        assert!(
            !accepted(&index),
            "same logical ImageId/digest cannot grant full Ref credit: field={field}"
        );
    }
}

// 这里只校metadata gate；不把合成record冒充领域/CAS证明。
struct ExactProfileAdapter {
    body: u64,
    delta: u64,
}
impl ProjectDomainAdapter for ExactProfileAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        RegistryAdapter.domain()
    }
    fn supports(&self, kind: &db::AssetKind) -> bool {
        RegistryAdapter.supports(kind)
    }
    fn create_document(&self, owner: AssetId) -> Result<Vec<u8>> {
        RegistryAdapter.create_document(owner)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<()> {
        RegistryAdapter.validate_document(bytes)
    }
    fn apply_action(
        &self,
        owner: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &cell_semantics::SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult> {
        RegistryAdapter.apply_action(owner, bytes, revision, request)
    }
    fn persistence_descriptor(&self) -> Option<crate::ProjectDomainPersistenceDescriptor> {
        Some(crate::ProjectDomainPersistenceDescriptor {
            canonical_codec: "profile.codec",
            canonical_version: 1,
            working_schema: "profile.working",
            delta_version: 1,
            operations: &[],
            max_body_bytes: self.body,
            max_delta_bytes: self.delta,
            max_paired_diff_bytes: 64,
        })
    }
}
fn exact_profile_fixture() -> (ExactImageProfile, ResolvedImage) {
    let body = r(Role::RawBody, b"body");
    let record = image_record::retain(
        Image {
            pinned_content: Vec::new(),
            auxiliary: Vec::new(),
            id: ImageId::from_raw(id(21)),
            owner: AssetId::from_raw(id(22)),
            author_revision: 3,
            codec: CodecIdentity {
                domain: "test.reuse".into(),
                canonical_codec: "profile.codec".into(),
                canonical_version: 1,
                working_schema: "profile.working".into(),
                delta_version: 1,
            },
            representation: Representation::Full {
                semantic_digest: body.digest,
                body,
            },
        },
        &mut Budget::cold(),
    )
    .unwrap();
    let current = ResolvedImage {
        record: record.clone(),
        body: Vec::<u8>::new().into(),
        canonical_len: Some(32),
        opened_by: None,
        transition_proof: None,
    };
    (
        ExactImageProfile {
            reference: r(Role::Image, b"exact-image"),
            record,
            body_upper: 32,
            canonical_len: Some(32),
        },
        current,
    )
}
#[test]
fn exact_profile_metadata_keeps_full_reference_and_current_image_identity() {
    let (base, current) = exact_profile_fixture();
    assert!(Arc::ptr_eq(&base.record, &current.record));
    let adapter = ExactProfileAdapter {
        body: 64,
        delta: 64,
    };
    assert!(
        current_exact_profile(project(), &base, &current, &adapter, &mut Budget::cold()).unwrap()
    );
    for field in 0..7 {
        let (mut exact, current) = exact_profile_fixture();
        match field {
            0 => exact.reference.project = db::ProjectId::from_raw(id(23)),
            1 => exact.reference.role = Role::RawBody,
            2 => exact.reference.version += 1,
            3 => Arc::make_mut(&mut exact.record).id = ImageId::from_raw(id(23)),
            4 => Arc::make_mut(&mut exact.record).owner = AssetId::from_raw(id(23)),
            5 => Arc::make_mut(&mut exact.record).author_revision += 1,
            6 => Arc::make_mut(&mut exact.record)
                .codec
                .working_schema
                .push_str(".changed"),
            _ => unreachable!(),
        }
        if field >= 3 {
            assert!(!Arc::ptr_eq(&exact.record, &current.record));
        }
        assert!(
            !current_exact_profile(project(), &exact, &current, &adapter, &mut Budget::cold())
                .unwrap_or(false),
            "metadata cannot borrow another complete identity: {field}"
        );
    }
    // Map原键必须等于完整Ref的digest；没有重新编码metadata来替代实际材料。
    let (exact, current) = exact_profile_fixture();
    let mut wrong_key = BTreeMap::new();
    wrong_key.insert(
        BlobId::for_bytes(b"foreign-map-key"),
        (exact.reference, current),
    );
    let error = retain_exact_profiles(wrong_key, &mut Budget::cold())
        .err()
        .unwrap();
    assert!(
        error
            .message
            .contains("exact profile original key identity")
    );
}
#[test]
fn exact_profile_metadata_rechecks_current_body_canonical_raw_and_delta_limits() {
    let (mut exact, current) = exact_profile_fixture();
    let adapter = ExactProfileAdapter { body: 32, delta: 8 };
    let allowed = |exact: &ExactImageProfile, adapter: &ExactProfileAdapter| {
        current_exact_profile(project(), exact, &current, adapter, &mut Budget::cold()).unwrap()
    };
    assert!(allowed(&exact, &adapter));
    assert!(!allowed(
        &exact,
        &ExactProfileAdapter { body: 31, delta: 8 }
    ));
    exact.canonical_len = None;
    assert!(!allowed(&exact, &adapter));
    exact.canonical_len = Some(33);
    assert!(!allowed(&exact, &adapter));
    exact.canonical_len = Some(32);
    let Representation::Full { body, .. } = &mut Arc::make_mut(&mut exact.record).representation
    else {
        unreachable!()
    };
    body.length = 33;
    assert!(!allowed(&exact, &adapter));
    let mut delta = r(Role::Delta, b"delta");
    delta.length = 1032;
    Arc::make_mut(&mut exact.record).representation = Representation::Delta {
        base: ImageId::from_raw(id(24)),
        delta,
        reverse: false,
    };
    assert!(allowed(&exact, &adapter));
    assert!(!allowed(
        &exact,
        &ExactProfileAdapter { body: 32, delta: 7 }
    ));
    exact.body_upper = 33;
    assert!(!allowed(&exact, &adapter));
}

// 仅构造只读库存gate的合成证明；真实鲜读/hash仍由integration_tests观察。
fn inherited_fact_coverage(before: &mut ValidatedState, references: &[ObjectRef]) {
    let mut b = Budget::cold();
    let mut required = RequiredCollector::new(project(), None, &mut b).unwrap();
    required.record_verified(&before.reference, &mut b).unwrap();
    for reference in references {
        required.record_verified(reference, &mut b).unwrap();
    }
    let required = required.finish(&mut b).unwrap();
    before.coverage = Some(
        crate::reference_format::closure::VerifiedCoverage::baseline(
            project(),
            before.reference.clone(),
            before.root.cursor.session,
            before.root.cursor.seq,
            &required,
            &mut b,
        )
        .unwrap(),
    );
    before.required = required;
}

#[test]
fn inherited_object_fact_redundancy_requires_exact_source_coverage_and_keeps_define_visit() {
    let mut prior = before(Vec::new());
    let reference = r(Role::RawBody, b"covered-noop-material");
    let (key, fact) = history_ledger::Fact::object(reference.clone(), Vec::new());
    prior
        .history_ledger
        .define(project(), key, fact.clone(), &mut Budget::cold())
        .unwrap();
    assert!(
        !inherited_object_fact_is_redundant(&prior, key, &fact, &mut Budget::cold()).unwrap(),
        "a missing prior inventory falls back to the original append"
    );
    inherited_fact_coverage(&mut prior, &[]);
    assert!(
        !inherited_object_fact_is_redundant(&prior, key, &fact, &mut Budget::cold()).unwrap(),
        "ledger membership alone cannot remove a reference from RequiredCollector"
    );
    inherited_fact_coverage(&mut prior, &[reference]);
    let mut job = Budget::cold();
    let mut b = job.take_allowance(1, 0, 1 << 20, 0, 0).unwrap();
    assert!(inherited_object_fact_is_redundant(&prior, key, &fact, &mut b).unwrap());
    let left = b.remaining_allowance();
    assert_eq!(
        (left.visits, left.logical_io, left.stage, left.resident),
        (0, 0, 0, 0)
    );
    assert!(
        left.work < 1 << 20,
        "lookup and inventory comparison still consume work"
    );
    assert_eq!(prior.history_ledger.logical_bytes(), 0);
}

#[test]
fn inherited_object_fact_redundancy_rejects_conflicting_inventory_and_never_promotes_shallow() {
    let mut prior = before(Vec::new());
    let reference = r(Role::RawBody, b"inventory-exact-identity");
    let (key, fact) = history_ledger::Fact::object(reference.clone(), Vec::new());
    prior
        .history_ledger
        .define(project(), key, fact.clone(), &mut Budget::cold())
        .unwrap();
    let mut different_identity = reference.clone();
    different_identity.length += 1;
    inherited_fact_coverage(&mut prior, &[different_identity]);
    let error =
        inherited_object_fact_is_redundant(&prior, key, &fact, &mut Budget::cold()).unwrap_err();
    assert!(
        error
            .message
            .contains("verified reference identity conflict")
    );
    inherited_fact_coverage(&mut prior, &[reference]);
    let mut shallow = fact;
    shallow.complete = false;
    assert!(
        !inherited_object_fact_is_redundant(&prior, key, &shallow, &mut Budget::cold()).unwrap(),
        "a complete prior does not turn this state's shallow material into a complete definition"
    );
}

fn mapping_index(keys: impl IntoIterator<Item = u32>) -> Index {
    let mut index = Index::default();
    let mut b = Budget::cold();
    for key in keys {
        let label = format!("image-{key:04}");
        let value = r(Role::Image, label.as_bytes());
        index = index.put(label, value, &mut b).unwrap();
    }
    index
}

// 原实现的独立语义oracle：不使用归并或新helper，也不假定两树的形状相同。
fn mappings_via_original_gets(before: &Index, current: &Index, b: &mut Budget) -> Result<bool> {
    for (key, reference) in before.entries(b)? {
        if current.get(key, b)? != Some(reference) {
            return Ok(false);
        }
    }
    Ok(true)
}

#[test]
fn exact_image_mapping_subset_matches_original_gets_across_deep_different_trees() {
    // 97个旧键跨多个16项leaf；当前树反向构建，并在首/中/尾插入新映射。
    let before = mapping_index((0..97).map(|key| key * 2 + 1));
    let current = mapping_index((0..201).rev());
    assert_eq!((before.len(), current.len()), (97, 201));
    let mut original_budget = Budget::cold();
    let original_start = original_budget.remaining_allowance().visits;
    let expected = mappings_via_original_gets(&before, &current, &mut original_budget).unwrap();
    let original_visits = original_start - original_budget.remaining_allowance().visits;
    let mut merged_budget = Budget::cold();
    let merged_start = merged_budget.remaining_allowance().visits;
    assert_eq!(
        retains_exact_image_mappings(&before, &current, &mut merged_budget).unwrap(),
        expected
    );
    assert!(expected);
    let merged_visits = merged_start - merged_budget.remaining_allowance().visits;
    assert!(
        merged_visits > 0,
        "real tree enumeration must still consume visits"
    );
    assert!(
        merged_visits < original_visits / 2,
        "the optimization must remove repeated root-to-leaf work: merged={merged_visits}, original={original_visits}"
    );
    let mut empty_budget_owner = Budget::cold();
    let mut empty_budget = empty_budget_owner.take_allowance(0, 0, 0, 0, 0).unwrap();
    assert!(
        retains_exact_image_mappings(&Index::default(), &current, &mut empty_budget).unwrap(),
        "an empty old set has no material or carrier to enumerate"
    );
    assert!(
        !retains_exact_image_mappings(&before, &Index::default(), &mut Budget::cold()).unwrap()
    );
}

#[test]
fn exact_image_mapping_subset_rejects_missing_keys_and_every_remapped_reference_field() {
    let before = mapping_index(0..97);
    for missing in [0, 48, 96] {
        let key = format!("image-{missing:04}");
        let current = before.remove(&key, &mut Budget::cold()).unwrap();
        let expected = mappings_via_original_gets(&before, &current, &mut Budget::cold()).unwrap();
        assert!(!expected);
        assert_eq!(
            retains_exact_image_mappings(&before, &current, &mut Budget::cold()).unwrap(),
            expected,
            "an old mapping cannot disappear: {missing}"
        );
    }
    let key = "image-0048";
    let original = before.get(key, &mut Budget::cold()).unwrap().unwrap();
    for field in 0..5 {
        let mut replacement = original.clone();
        match field {
            0 => replacement.project = db::ProjectId::from_raw(id(24)),
            1 => replacement.role = Role::RawBody,
            2 => replacement.version += 1,
            3 => replacement.digest = BlobId::for_bytes(b"replacement-image-digest"),
            4 => replacement.length += 1,
            _ => unreachable!(),
        }
        let current = before
            .put(key.into(), replacement, &mut Budget::cold())
            .unwrap();
        let expected = mappings_via_original_gets(&before, &current, &mut Budget::cold()).unwrap();
        assert!(!expected);
        assert_eq!(
            retains_exact_image_mappings(&before, &current, &mut Budget::cold()).unwrap(),
            expected,
            "digest equality alone cannot retain an Image mapping: field={field}"
        );
    }
}

#[test]
fn exact_image_mapping_subset_prepays_each_allocation_axis_before_any_tree_visit() {
    let before = mapping_index(0..33);
    let current = mapping_index((0..65).rev());
    let expected_before = before.entries(&mut Budget::cold()).unwrap();
    let expected_current = current.entries(&mut Budget::cold()).unwrap();
    for (work, stage, resident, message) in [
        (0, 1 << 20, 1 << 20, "object pass work"),
        (1 << 20, 0, 1 << 20, "staging"),
        (1 << 20, 1 << 20, 0, "decoded resident"),
    ] {
        let mut owner = Budget::cold();
        let mut b = owner.take_allowance(0, 0, work, stage, resident).unwrap();
        let error = retains_exact_image_mappings(&before, &current, &mut b).unwrap_err();
        assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
        if resident == 0 {
            let detail = error
                .message
                .strip_prefix("decoded resident; requested=")
                .expect("resident prepayment must retain its original error prefix");
            let (requested, caller) = detail
                .split_once("; remaining=0; caller=")
                .expect("resident failure must report the actual zero remaining allowance");
            assert!(requested.parse::<u64>().unwrap() > 0);
            let (file_and_line, column) = caller.rsplit_once(':').unwrap();
            let (file, line) = file_and_line.rsplit_once(':').unwrap();
            assert!(!file.is_empty());
            assert!(line.parse::<u32>().unwrap() > 0);
            assert!(column.parse::<u32>().unwrap() > 0);
            assert_eq!(b.remaining_allowance().resident, 0);
        } else {
            assert_eq!(
                error.message, message,
                "prepayment must precede tree traversal"
            );
        }
        assert_eq!(b.remaining_allowance().visits, 0);
        assert_eq!(
            before.entries(&mut Budget::cold()).unwrap(),
            expected_before
        );
        assert_eq!(
            current.entries(&mut Budget::cold()).unwrap(),
            expected_current
        );
    }
}

#[test]
fn retained_image_mapping_proof_reuses_known_keys_but_distinguishes_absent_and_new_keys() {
    let before = mapping_index((0..33).map(|key| key * 2 + 1));
    let current = mapping_index((0..69).rev());
    let proof = retain_exact_image_mappings(&before, &current, &mut Budget::cold())
        .unwrap()
        .unwrap();
    let mut owner = Budget::cold();
    let mut no_visits = owner.take_allowance(0, 0, 1 << 20, 0, 0).unwrap();
    assert!(
        proof
            .matches(&before, &current, "image-0033", &mut no_visits)
            .unwrap(),
        "a known mapping uses this exact pair's completed subset proof"
    );
    let left = no_visits.remaining_allowance();
    assert_eq!(
        (left.visits, left.logical_io, left.stage, left.resident),
        (0, 0, 0, 0)
    );
    assert!(left.work < 1 << 20, "binary search still prepays its work");
    for (key, expected) in [("image-0999", true), ("image-0000", false)] {
        let mut b = Budget::cold();
        let initial = b.remaining_allowance().visits;
        assert_eq!(
            proof.matches(&before, &current, key, &mut b).unwrap(),
            expected
        );
        assert!(
            b.remaining_allowance().visits < initial,
            "an absent old key must query the current index"
        );
        assert_eq!(
            expected,
            current.get(key, &mut Budget::cold()).unwrap()
                == before.get(key, &mut Budget::cold()).unwrap()
        );
    }
    let empty = Index::default();
    let empty_proof = retain_exact_image_mappings(&empty, &current, &mut Budget::cold())
        .unwrap()
        .unwrap();
    assert!(
        !empty_proof
            .matches(&empty, &current, "image-0000", &mut Budget::cold())
            .unwrap()
    );
    assert!(
        empty_proof
            .matches(&empty, &current, "image-0999", &mut Budget::cold())
            .unwrap()
    );
}

#[test]
fn retained_image_mapping_proof_requires_both_exact_index_allocations_and_paid_lookup_work() {
    let before = mapping_index(0..33);
    let current = mapping_index((0..65).rev());
    let proof = retain_exact_image_mappings(&before, &current, &mut Budget::cold())
        .unwrap()
        .unwrap();
    let before_entries = before.entries(&mut Budget::cold()).unwrap();
    let current_entries = current.entries(&mut Budget::cold()).unwrap();
    let before_clone = before.clone();
    let current_clone = current.clone();
    for (other_before, other_current) in [
        (&before, &current_clone),
        (&before_clone, &current),
        (&before_clone, &current_clone),
    ] {
        let mut owner = Budget::cold();
        let mut no_visits = owner.take_allowance(0, 0, 1 << 20, 0, 0).unwrap();
        let error = proof
            .matches(other_before, other_current, "image-0016", &mut no_visits)
            .unwrap_err();
        assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
        assert!(
            error.message.contains("object visits"),
            "even an equal cloned Index must use the original tree lookup fallback"
        );
        let mut b = Budget::cold();
        let initial = b.remaining_allowance().visits;
        assert!(
            proof
                .matches(other_before, other_current, "image-0016", &mut b)
                .unwrap()
        );
        assert!(b.remaining_allowance().visits < initial);
    }
    let missing_current = current.remove("image-0016", &mut Budget::cold()).unwrap();
    assert!(
        !proof
            .matches(&before, &missing_current, "image-0016", &mut Budget::cold())
            .unwrap()
    );
    let mut changed_ref = before
        .get("image-0016", &mut Budget::cold())
        .unwrap()
        .unwrap()
        .clone();
    changed_ref.length += 1;
    let changed_before = before
        .put("image-0016".into(), changed_ref, &mut Budget::cold())
        .unwrap();
    assert!(
        !proof
            .matches(&changed_before, &current, "image-0016", &mut Budget::cold())
            .unwrap()
    );
    let mut owner = Budget::cold();
    let mut no_work = owner.take_allowance(0, 0, 0, 0, 0).unwrap();
    let error = proof
        .matches(&before, &current, "image-0016", &mut no_work)
        .unwrap_err();
    assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
    assert_eq!(error.message, "object pass work");
    assert_eq!(before.entries(&mut Budget::cold()).unwrap(), before_entries);
    assert_eq!(
        current.entries(&mut Budget::cold()).unwrap(),
        current_entries
    );
}

#[test]
fn retained_image_reference_queries_use_proven_old_rows_and_keep_new_and_absent_keys_distinct() {
    let before = mapping_index(0..33);
    let current = mapping_index((0..65).rev());
    let proof = retain_exact_image_mappings(&before, &current, &mut Budget::cold())
        .unwrap()
        .unwrap();
    let expected = before
        .get("image-0016", &mut Budget::cold())
        .unwrap()
        .unwrap()
        .clone();
    let mut owner = Budget::cold();
    let mut only_work = owner.take_allowance(0, 0, 1 << 20, 0, 0).unwrap();
    assert_eq!(
        proof
            .exact_reference(&before, &current, "image-0016", &mut only_work)
            .unwrap(),
        Some(expected.clone())
    );
    assert_eq!(
        proof
            .current_reference(&current, "image-0016", &mut only_work)
            .unwrap(),
        Some(expected)
    );
    for key in ["image-0048", "image-9999"] {
        assert_eq!(
            proof
                .exact_reference(&before, &current, key, &mut only_work)
                .unwrap(),
            None,
            "without an old mapping no prior image may be reused"
        );
        let expected = current.get(key, &mut Budget::cold()).unwrap().cloned();
        let mut b = Budget::cold();
        let initial = b.remaining_allowance().visits;
        assert_eq!(
            proof.current_reference(&current, key, &mut b).unwrap(),
            expected
        );
        assert!(
            b.remaining_allowance().visits < initial,
            "new/absent rows must still query current"
        );
    }
    let left = only_work.remaining_allowance();
    assert_eq!(
        (left.visits, left.logical_io, left.stage, left.resident),
        (0, 0, 0, 0)
    );
    assert!(
        left.work < 1 << 20,
        "metadata lookup and Ref copies remain paid"
    );
    let empty = Index::default();
    assert_eq!(
        proof
            .exact_reference(&before, &empty, "image-0016", &mut only_work)
            .unwrap(),
        None,
        "currentNone must return before querying a nonempty prior even when pointer differs"
    );
}

#[test]
fn retained_image_reference_queries_fall_back_for_other_index_handles_and_full_identity_changes() {
    let before = mapping_index(0..33);
    let current = mapping_index((0..65).rev());
    let proof = retain_exact_image_mappings(&before, &current, &mut Budget::cold())
        .unwrap()
        .unwrap();
    let key = "image-0016";
    let expected = before
        .get(key, &mut Budget::cold())
        .unwrap()
        .unwrap()
        .clone();
    let before_clone = before.clone();
    let current_clone = current.clone();
    for (other_before, other_current) in [(&before_clone, &current), (&before, &current_clone)] {
        let mut owner = Budget::cold();
        let mut zero_visits = owner.take_allowance(0, 0, 1 << 20, 0, 0).unwrap();
        assert_eq!(
            proof
                .exact_reference(other_before, other_current, key, &mut zero_visits)
                .unwrap_err()
                .code,
            crate::ProjectErrorCode::BudgetExceeded
        );
        assert_eq!(
            proof
                .exact_reference(other_before, other_current, key, &mut Budget::cold())
                .unwrap(),
            Some(expected.clone())
        );
    }
    let mut owner = Budget::cold();
    let mut zero_visits = owner.take_allowance(0, 0, 1 << 20, 0, 0).unwrap();
    assert_eq!(
        proof
            .current_reference(&current_clone, key, &mut zero_visits)
            .unwrap_err()
            .code,
        crate::ProjectErrorCode::BudgetExceeded
    );
    for field in 0..5 {
        let mut replacement = expected.clone();
        match field {
            0 => replacement.project = db::ProjectId::from_raw(id(24)),
            1 => replacement.role = Role::RawBody,
            2 => replacement.version += 1,
            3 => replacement.digest = BlobId::for_bytes(b"query-changed-image"),
            4 => replacement.length += 1,
            _ => unreachable!(),
        }
        let changed_current = current
            .put(key.into(), replacement.clone(), &mut Budget::cold())
            .unwrap();
        assert_eq!(
            proof
                .exact_reference(&before, &changed_current, key, &mut Budget::cold())
                .unwrap(),
            None,
            "another current full identity cannot borrow old metadata: {field}"
        );
        assert_eq!(
            proof
                .current_reference(&changed_current, key, &mut Budget::cold())
                .unwrap(),
            Some(replacement.clone()),
            "unproven current handle still returns its actual complete Ref via get"
        );
        let changed_before = before
            .put(key.into(), replacement, &mut Budget::cold())
            .unwrap();
        assert_eq!(
            proof
                .exact_reference(&changed_before, &current, key, &mut Budget::cold())
                .unwrap(),
            None
        );
    }
    for exact in [false, true] {
        let mut owner = Budget::cold();
        let mut no_work = owner.take_allowance(0, 0, 0, 0, 0).unwrap();
        let error = if exact {
            proof.exact_reference(&before, &current, key, &mut no_work)
        } else {
            proof.current_reference(&current, key, &mut no_work)
        }
        .unwrap_err();
        assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
        assert_eq!(error.message, "object pass work");
    }
    assert_eq!(
        before.get(key, &mut Budget::cold()).unwrap(),
        Some(&expected)
    );
    assert_eq!(
        current.get(key, &mut Budget::cold()).unwrap(),
        Some(&expected)
    );
}
