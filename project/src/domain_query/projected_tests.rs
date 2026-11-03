use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_storage::MemoryStorage;
use std::sync::atomic::{AtomicUsize, Ordering};

struct ProjectionAdapter(Arc<AtomicUsize>);

impl ProjectDomainAdapter for ProjectionAdapter {
    fn domain(&self) -> SemanticName {
        "test.projection".parse().unwrap()
    }
    fn supports(&self, kind: &db::AssetKind) -> bool {
        *kind == db::AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"body".to_vec())
    }
    fn validate_document(&self, _: &[u8]) -> Result<(), ProjectCommandError> {
        Ok(())
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        Err(invalid("unused action"))
    }
    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
        Ok(ProjectDomainSchema {
            schema_version: SEMANTIC_SCHEMA_VERSION,
            domain: self.domain(),
            operations: vec![
                domain_operation("test.set", &["test.node"], "Set test value", vec![]),
                domain_operation("test.clear", &["test.node"], "Clear test value", vec![]),
            ],
        })
    }
    fn query_snapshot_with_project(
        &self,
        _: ProjectId,
        asset: AssetId,
        _: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let mut result = SemanticSnapshot::new(self.domain(), revision);
        let root = node_ref(asset, "first");
        result.nodes = ["first", "second", "third"]
            .into_iter()
            .map(|name| {
                let reference = node_ref(asset, name);
                SemanticNode {
                    reference: reference.clone(),
                    kind: "test.node".parse().unwrap(),
                    label: name.into(),
                    description: Some("Description".into()),
                    state: Default::default(),
                    properties: [
                        (
                            "test.value".parse().unwrap(),
                            property(SemanticValue::Text(format!("value:{name}"))),
                        ),
                        (
                            "test.large".parse().unwrap(),
                            property(SemanticValue::Text("x".repeat(4096))),
                        ),
                        (
                            "test.omitted".parse().unwrap(),
                            property(SemanticValue::Bool(true)),
                        ),
                    ]
                    .into_iter()
                    .collect(),
                    relations: if name == "first" {
                        vec![]
                    } else {
                        vec![SemanticRelation {
                            kind: "semantic.contained_by".parse().unwrap(),
                            source: reference,
                            target: root.clone(),
                            label: None,
                        }]
                    },
                    affordances: self
                        .operation_schema()
                        .unwrap()
                        .operations
                        .into_iter()
                        .map(|op| op.action)
                        .collect(),
                    origin: None,
                }
            })
            .collect();
        Ok(result)
    }
}

fn property(value: SemanticValue) -> SemanticProperty {
    SemanticProperty {
        value,
        mutable: true,
        sensitive: false,
    }
}
fn node_ref(asset: AssetId, name: &str) -> SemanticRef {
    SemanticRef::document_path(
        "test.node".parse().unwrap(),
        asset.into_raw(),
        SemanticPath::new(name).unwrap(),
    )
}

struct Fixture {
    state: ProjectResourceState,
    principal: PrincipalContext,
    asset: AssetId,
    storage: MemoryStorage,
    adapters: Vec<Arc<dyn ProjectDomainAdapter>>,
    snapshot_calls: Arc<AtomicUsize>,
}

impl Fixture {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(99_100_000);
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(ids.generate(), "Projection");
        let asset = ids.generate();
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                kind: db::AssetKind::Binary,
                path: db::AssetPath::new("Main.bin").unwrap(),
                display_name: "Main".into(),
                tags: Default::default(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                "asset.view".parse().unwrap(),
                db::project_scope(&catalog).unwrap(),
                Effect::Allow,
            ))
            .unwrap();
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: "test.projection".into(),
                bytes: b"body".to_vec().into(),
                revision: 7,
                dirty: true,
            },
        );
        let snapshot_calls = Arc::new(AtomicUsize::new(0));
        Self {
            state,
            principal,
            asset,
            storage: MemoryStorage::default(),
            adapters: vec![Arc::new(ProjectionAdapter(snapshot_calls.clone()))],
            snapshot_calls,
        }
    }

    async fn projected(
        &self,
        request: &ProjectDomainQuery,
        projection: &ProjectDomainProjection,
    ) -> Result<ProjectDomainProjectedView, ProjectCommandError> {
        query_projected_at_head(
            &self.storage,
            &self.state,
            ProjectRevision::new(3),
            ProjectAccessMode::ReadOnly,
            &self.principal,
            &self.adapters,
            request,
            None,
            false,
            projection,
        )
        .await
    }
}

#[test]
fn projected_fields_match_full_source_and_scope_uses_omitted_relations() {
    pollster::block_on(async {
        let fixture = Fixture::new();
        let mut request = ProjectDomainQuery::new(fixture.asset);
        request.query.scope = Some(node_ref(fixture.asset, "first"));
        request.query.include_descendants = true;
        let full = query(
            &fixture.storage,
            &fixture.state,
            ProjectRevision::new(3),
            ProjectAccessMode::ReadOnly,
            &fixture.principal,
            &fixture.adapters,
            &request,
        )
        .await
        .unwrap();
        let before = fixture.state.clone();
        let projection = ProjectDomainProjection {
            properties: Some(
                [
                    "test.value".parse().unwrap(),
                    "test.absent".parse().unwrap(),
                ]
                .into_iter()
                .collect(),
            ),
            include_affordances: true,
            ..Default::default()
        };
        let page = fixture.projected(&request, &projection).await.unwrap();
        assert_eq!(fixture.state, before);
        assert_eq!(page.coverage.matched_nodes, Some(3));
        assert!(page.coverage.nodes_complete);
        assert!(page.schema.is_none());
        assert_eq!(
            page.schema_ref,
            BlobId::for_bytes(&serde_json::to_vec(&full.schema).unwrap())
        );
        for (node, source) in page.nodes.iter().zip(&full.snapshot.nodes) {
            assert_eq!(node.reference, source.reference);
            assert_eq!(node.state, source.state);
            assert_eq!(node.properties.len(), 1);
            assert_eq!(
                node.properties[&"test.value"
                    .parse::<cell_semantics::SemanticName>()
                    .unwrap()],
                source.properties[&"test.value"
                    .parse::<cell_semantics::SemanticName>()
                    .unwrap()]
            );
            assert_eq!(
                node.source_omissions[&"test.omitted"
                    .parse::<cell_semantics::SemanticName>()
                    .unwrap()],
                source.properties[&"test.omitted"
                    .parse::<cell_semantics::SemanticName>()
                    .unwrap()]
            );
            assert!(node.relations.is_none());
            assert!(node.description.is_none());
            assert_eq!(node.affordances.as_ref().unwrap().len(), 2);
        }
        assert!(
            serde_json::to_vec(&page).unwrap().len() < serde_json::to_vec(&full).unwrap().len() / 2
        );
    });
}

#[test]
fn projection_cursor_tracks_options_source_and_has_precise_coverage() {
    pollster::block_on(async {
        let mut fixture = Fixture::new();
        let mut request = ProjectDomainQuery::new(fixture.asset);
        request.query.limit = Some(1);
        let projection = ProjectDomainProjection::default();
        let first = fixture.projected(&request, &projection).await.unwrap();
        assert!(first.nodes[0].properties.is_empty());
        assert!(!first.nodes[0].source_omissions.is_empty());
        assert!(!first.coverage.nodes_complete);
        request.query.cursor = first.next_cursor;
        let saved = query_projected_at_head(
            &fixture.storage,
            &fixture.state,
            ProjectRevision::new(3),
            ProjectAccessMode::ReadOnly,
            &fixture.principal,
            &fixture.adapters,
            &request,
            None,
            true,
            &projection,
        )
        .await
        .unwrap_err();
        assert_eq!(saved.code, ProjectErrorCode::RevisionConflict);
        let next = fixture.projected(&request, &projection).await.unwrap();
        assert_eq!(next.coverage.page_start, 1);
        assert_eq!(next.nodes[0].label, "second");
        let changed = ProjectDomainProjection {
            include_description: true,
            ..projection.clone()
        };
        assert_eq!(
            fixture
                .projected(&request, &changed)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        fixture
            .state
            .working_copies
            .get_mut(&fixture.asset)
            .unwrap()
            .revision += 1;
        assert_eq!(
            fixture
                .projected(&request, &projection)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        // A full-query cursor cannot be consumed as a projected cursor.
        request.query.cursor = None;
        let full = query(
            &fixture.storage,
            &fixture.state,
            ProjectRevision::new(3),
            ProjectAccessMode::ReadOnly,
            &fixture.principal,
            &fixture.adapters,
            &request,
        )
        .await
        .unwrap();
        request.query.cursor = full.snapshot.next_cursor;
        assert_eq!(
            fixture
                .projected(&request, &projection)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
    });
}

#[test]
fn schema_only_authorizes_without_snapshot_and_operation_filter_keeps_source_fingerprint() {
    pollster::block_on(async {
        let mut fixture = Fixture::new();
        let request = ProjectDomainQuery::new(fixture.asset);
        let projection = ProjectDomainProjection {
            schema_only: true,
            include_schema: true,
            ..Default::default()
        };
        let full_schema = fixture.projected(&request, &projection).await.unwrap();
        let selected = ProjectDomainProjection {
            schema_operation: Some("test.set".parse().unwrap()),
            ..projection.clone()
        };
        let selected_schema = fixture.projected(&request, &selected).await.unwrap();
        assert_eq!(selected_schema.schema_ref, full_schema.schema_ref);
        assert_eq!(selected_schema.schema.as_ref().unwrap().operations.len(), 1);
        assert_eq!(selected_schema.coverage.matched_nodes, None);
        assert!(!selected_schema.coverage.nodes_complete);
        assert_eq!(fixture.snapshot_calls.load(Ordering::SeqCst), 0);
        let unknown = ProjectDomainProjection {
            schema_operation: Some("test.unknown".parse().unwrap()),
            ..projection.clone()
        };
        assert_eq!(
            fixture
                .projected(&request, &unknown)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::Unsupported
        );
        let mut paged = request.clone();
        paged.query.limit = Some(1);
        assert_eq!(
            fixture
                .projected(&paged, &projection)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::InvalidRequest
        );
        fixture.principal = PrincipalContext::new(SequenceIdGenerator::new(99_200_000).generate());
        assert_eq!(
            fixture
                .projected(&request, &projection)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::PermissionDenied
        );
    });
}

#[test]
fn budget_applies_to_metadata_and_body_and_pagination_never_stalls() {
    pollster::block_on(async {
        let fixture = Fixture::new();
        let request = ProjectDomainQuery::new(fixture.asset);
        let projection = ProjectDomainProjection {
            properties: None,
            max_bytes: 7 * 1024,
            ..Default::default()
        };
        let page = fixture.projected(&request, &projection).await.unwrap();
        assert_eq!(page.nodes.len(), 1);
        assert!(page.next_cursor.is_some());
        assert!(serde_json::to_vec(&page).unwrap().len() <= projection.max_bytes as usize);
        let tiny = ProjectDomainProjection {
            max_bytes: 1,
            ..Default::default()
        };
        assert_eq!(
            fixture.projected(&request, &tiny).await.unwrap_err().code,
            ProjectErrorCode::BudgetExceeded
        );
        let schema_tiny = ProjectDomainProjection {
            schema_only: true,
            max_bytes: 1,
            ..Default::default()
        };
        assert_eq!(
            fixture
                .projected(&request, &schema_tiny)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::BudgetExceeded
        );
    });
}
