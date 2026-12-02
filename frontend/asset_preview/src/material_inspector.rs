//! 材质定义 Inspector 入口及材质作者命令的共享接口。
use std::collections::BTreeMap;

use cell_3d::asset::PbrBaseParameters;
use cell_project::{
    ProjectAuthorDocument, ProjectPreparedCommand, ProjectRevision, ProjectSessionPort,
    ProjectSessionPortError,
};
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticRef, SemanticRequestId, SemanticValue,
};
use db::{AssetId, ProjectId};
use scene_editor::ThreeDResourceAdapter;

#[path = "material_definition_inspector.rs"]
mod definition;
pub use definition::{
    DEFINITION_INSPECTOR_TEMPLATE, MaterialDefinitionApplyRequest, MaterialDefinitionBaseline,
    MaterialDefinitionInspector, MaterialDefinitionInspectorDecision,
    MaterialDefinitionInspectorFrame, MaterialDefinitionInspectorWork, MaterialTextureOption,
};

pub const INSPECTOR_STYLES: &str =
    eui_components::inspector_styles!(include_str!("../ui/material_inspector.eui.css"));

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
/// 材质作者来源的项目、资产、项目修订和作者修订身份。
pub struct MaterialAuthorVersion {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub author_revision: u64,
}
/// Host 提供当前已授权作者数据，不能用预览模型数据替代。
pub struct MaterialInspectorFrame<'a> {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub author: Option<&'a ProjectAuthorDocument>,
    pub writable: bool,
    pub pending: bool,
    pub error: Option<&'a str>,
}
#[derive(Clone, Debug, PartialEq)]
/// 基础 PBR 参数的一次确认，保留完整语义目标和原作者版本。
pub struct MaterialApplyRequest {
    pub version: MaterialAuthorVersion,
    pub target: SemanticRef,
    pub parameters: PbrBaseParameters,
}
impl MaterialApplyRequest {
    pub fn semantic_request(
        &self,
        request_id: SemanticRequestId,
    ) -> Result<SemanticActionRequest, ProjectSessionPortError> {
        let PbrBaseParameters {
            base_color,
            metallic,
            roughness,
            emissive,
            normal_scale,
            occlusion_strength,
        } = &self.parameters;
        let fields = BTreeMap::from([
            (
                name("material.base_color"),
                SemanticValue::List(base_color.map(SemanticValue::Number).to_vec()),
            ),
            (name("material.metallic"), SemanticValue::Number(*metallic)),
            (
                name("material.roughness"),
                SemanticValue::Number(*roughness),
            ),
            (
                name("material.emissive"),
                SemanticValue::List(emissive.map(SemanticValue::Number).to_vec()),
            ),
            (
                name("material.normal_scale"),
                SemanticValue::Number(*normal_scale),
            ),
            (
                name("material.occlusion_strength"),
                SemanticValue::Number(*occlusion_strength),
            ),
        ]);
        Ok(SemanticActionRequest {
            request_id,
            target: self.target.clone(),
            operation: name("material.pbr_parameters_set"),
            arguments: BTreeMap::from([(
                name("material.parameters"),
                SemanticValue::Object(fields),
            )]),
            expected_revision: Some(self.version.author_revision),
            dry_run: false,
        })
    }
    /// 不新建会话或 Principal；准备阶段保留原读取基线。
    pub async fn prepare(
        &self,
        port: &dyn ProjectSessionPort,
        request_id: SemanticRequestId,
        label: String,
        context: cell_storage::OperationContext,
    ) -> Result<Option<ProjectPreparedCommand>, ProjectSessionPortError> {
        ThreeDResourceAdapter::prepare_material_action(
            port,
            self.version.project,
            self.version.asset,
            self.version.project_revision,
            self.semantic_request(request_id)?,
            label,
            context,
        )
        .await
    }
}
/// Host 对原作者请求的处理结果。
pub enum MaterialSubmissionResult {
    Applied,
    NoChange,
    Rejected(String),
    /// Host 尚不能确定结果；锁定精确 submitted 请求直到原 Session 核实，
    /// 不能转回 Draft。
    Unknown(String),
}

fn name(value: &str) -> SemanticName {
    value.parse().expect("built-in material name")
}

#[cfg(test)]
#[path = "material_inspector_tests.rs"]
mod tests;
