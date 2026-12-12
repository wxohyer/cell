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
