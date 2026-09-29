use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_storage::MemoryStorage;

struct SourceAdapter(AssetId);
impl ProjectDomainAdapter for SourceAdapter {
    fn domain(&self) -> SemanticName {
        "test.source_query".parse().unwrap()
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
        Err(invalid("unused"))
    }
    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
        Ok(ProjectDomainSchema {
            schema_version: SEMANTIC_SCHEMA_VERSION,
            domain: self.domain(),
            operations: vec![],
        })
    }
    fn query_source_requirements(
        &self,
        asset: AssetId,
        _: &[u8],
        sources: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        if asset == self.0 || sources.get_author(self.0).is_some() {
            Ok(ProjectDomainRelationCheck::Complete)
        } else {
            Ok(ProjectDomainRelationCheck::RequireAuthor(vec![
                ProjectDomainAssetReference {
                    asset: self.0,
                    expected_kind: Some(db::AssetKind::Binary),
                    pinned_revision: None,
                },
            ]))
        }
    }
    fn query_snapshot_with_sources(
        &self,
        _: ProjectId,
        asset: AssetId,
        _: &[u8],
        revision: u64,
        sources: &ProjectDomainDescriptors,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let source = sources
            .get_author(self.0)
            .ok_or_else(|| invalid("no authorized source"))?;
        let mut result = SemanticSnapshot::new(self.domain(), revision);
        result.nodes = ["first", "second"]
            .into_iter()
            .map(|name| SemanticNode {
                reference: SemanticRef::document_path(
                    "test.source_node".parse().unwrap(),
                    asset.into_raw(),
                    SemanticPath::new(name).unwrap(),
                ),
                kind: "test.source_node".parse().unwrap(),
                label: format!("{name}:{}", source.document_revision),
                description: None,
                state: Default::default(),
                properties: Default::default(),
                relations: vec![],
                affordances: vec![],
                origin: None,
            })
            .collect();
        Ok(result)
    }
}

#[test]
fn shared_query_is_readonly_authorized_and_cursor_tracks_source_revision() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(93_100_000);
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(ids.generate(), "Shared query");
        let owner: AssetId = ids.generate();
        let source: AssetId = ids.generate();
        let now = chrono::Utc::now();
        for (asset, name) in [(owner, "Owner.bin"), (source, "Source.bin")] {
            catalog.assets.insert(
                asset,
                db::AssetRecord {
                    id: asset,
                    kind: db::AssetKind::Binary,
                    path: db::AssetPath::new(name).unwrap(),
                    display_name: name.into(),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        let project_scope = db::project_scope(&catalog).unwrap();
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                "asset.view".parse().unwrap(),
                project_scope,
                Effect::Allow,
            ))
            .unwrap();
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        for asset in [owner, source] {
            state.working_copies.insert(
                asset,
                ProjectWorkingCopy {
                    domain: "test.source_query".into(),
                    revision: 3,
                    bytes: Arc::new(b"body".to_vec()),
                    dirty: true,
                },
            );
        }
        let storage = MemoryStorage::default();
        let adapters: Vec<Arc<dyn ProjectDomainAdapter>> = vec![Arc::new(SourceAdapter(source))];
        let mut request = ProjectDomainQuery::new(owner);
        request.query.limit = Some(1);
        let before = state.clone();
        let first = query(
            &storage,
            &state,
            ProjectRevision::new(7),
            ProjectAccessMode::ReadOnly,
            &principal,
            &adapters,
            &request,
        )
        .await
        .unwrap();
        assert_eq!(state, before);
        assert!(first.read_only);
        assert_eq!(first.snapshot.nodes[0].label, "first:3");
        request.query.cursor = first.snapshot.next_cursor.clone();
        assert!(request.query.cursor.is_some());
        let second = query(
            &storage,
            &state,
            ProjectRevision::new(7),
            ProjectAccessMode::ReadOnly,
            &principal,
            &adapters,
            &request,
        )
        .await
        .unwrap();
        assert_eq!(second.snapshot.nodes[0].label, "second:3");
        // Even if the owner and published project revision did not change, a
        // changed confirmed source invalidates continuation of its projection.
        state.working_copies.get_mut(&source).unwrap().revision += 1;
        assert!(
            query(
                &storage,
                &state,
                ProjectRevision::new(7),
                ProjectAccessMode::ReadOnly,
                &principal,
                &adapters,
                &request
            )
            .await
            .is_err()
        );
        request.query.cursor = None;
        let deny_scope = db::asset_scope(&state.catalog, source).unwrap();
        state
            .catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                "asset.view".parse().unwrap(),
                deny_scope,
                Effect::Deny,
            ))
            .unwrap();
        let denied = query(
            &storage,
            &state,
            ProjectRevision::new(7),
            ProjectAccessMode::ReadOnly,
            &principal,
            &adapters,
            &request,
        )
        .await
        .unwrap_err();
        assert_eq!(denied.code, ProjectErrorCode::PermissionDenied);
    });
}
