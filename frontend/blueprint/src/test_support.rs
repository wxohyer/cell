//! 仅供展示测试使用的当前作者工厂；即使独立视图测试也使用经校验 Definition 持有的图及其完整当前身份。
use blueprint_editor::{BlueprintDefinition, BlueprintEditor, GraphDefinition, GraphTarget};
use cell_id::{IdGeneratorExt, SystemIdGenerator};

pub(crate) fn current_graph(graph: &BlueprintEditor) -> GraphTarget {
    let mut ids = SystemIdGenerator;
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph_id = ids.generate();
    definition.graphs.push(GraphDefinition {
        id: graph_id,
        name: "Main".into(),
        locals: Vec::new(),
        data: graph.to_graph_data().expect("current author graph"),
    });
    definition
        .validate(Default::default())
        .expect("current definition");
    GraphTarget::Definition {
        definition: definition.id,
        graph: graph_id,
    }
}

#[derive(Default)]
struct PreparationBudget([u64; 3]);
impl cell_project::ProjectDomainPreparationBudget for PreparationBudget {
    fn reserve(
        &mut self,
        work: u64,
        stage: u64,
        resident: u64,
    ) -> Result<(), cell_project::ProjectCommandError> {
        for (used, next) in self.0.iter_mut().zip([work, stage, resident]) {
            *used = used
                .checked_add(next)
                .filter(|total| *total <= 64 << 20)
                .ok_or_else(|| {
                    cell_project::ProjectCommandError::new(
                        cell_project::ProjectErrorCode::BudgetExceeded,
                        "factory test environment budget",
                    )
                })?;
        }
        Ok(())
    }
}

pub(crate) fn prepared_adapter() -> blueprint_editor::BlueprintProjectAdapter {
    use cell_project::ProjectDomainAdapter;
    let adapter = blueprint_editor::BlueprintProjectAdapter::new();
    adapter
        .prepare_environment(&mut PreparationBudget::default())
        .unwrap();
    adapter
}

/// Real adapter baseline for input tests. This exercises command shape, reverse
/// diff and codec round trip, not the separate ProjectSession history.
pub(crate) struct MemberDocument {
    adapter: blueprint_editor::BlueprintProjectAdapter,
    bytes: Vec<u8>,
    pub context: crate::author_members::DeclarationContext,
    pub definition: std::sync::Arc<BlueprintDefinition>,
}

impl MemberDocument {
    pub fn new() -> Self {
        use cell_project::ProjectDomainAdapter;
        let adapter = prepared_adapter();
        let asset = SystemIdGenerator.generate();
        let bytes = adapter.create_document(asset).unwrap();
        let doc = blueprint_editor::decode_program(&bytes).unwrap();
        let definition = doc.attachment.inline_definition().unwrap().clone();
        let context = crate::author_members::DeclarationContext {
            project: SystemIdGenerator.generate(),
            asset,
            definition: definition.id,
            graph: Some(doc.main_graph),
            project_revision: cell_project::ProjectRevision::new(0),
            document_revision: 0,
        };
        Self {
            adapter,
            bytes,
            context,
            definition: definition.into(),
        }
    }

    pub fn apply_and_decode(
        &self,
        request: &crate::author_members::AuthorMemberRequest,
    ) -> BlueprintDefinition {
        use cell_project::ProjectDomainAdapter;
        let result = self
            .adapter
            .apply_action(
                self.context.asset,
                &self.bytes,
                0,
                &cell_semantics::SemanticActionRequest {
                    request_id: SystemIdGenerator.generate(),
                    target: request.target.clone(),
                    operation: request.operation.clone(),
                    arguments: request.arguments.clone(),
                    expected_revision: Some(0),
                    dry_run: false,
                },
            )
            .unwrap();
        assert!(!result.diff.changes.is_empty() && !result.reverse_diff.changes.is_empty());
        let doc = blueprint_editor::decode_program(&result.bytes).unwrap();
        let bytes = blueprint_editor::encode_program(&doc).unwrap();
        let reopened = blueprint_editor::decode_program(&bytes).unwrap();
        assert_eq!(
            doc.attachment.inline_definition(),
            reopened.attachment.inline_definition()
        );
        reopened.attachment.inline_definition().unwrap().clone()
    }
}
