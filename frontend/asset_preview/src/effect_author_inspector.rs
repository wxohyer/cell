//! 特效作者协议类型；读取、命令提交与恢复由 Host 会话负责，表单 UI 由 `ParticleInspector` 实现。

use cell_3d::{
    asset::{AssetData, AssetDocument},
    effects::EffectAsset,
};
use cell_project::{
    ProjectAuthorDocument, ProjectCommandId, ProjectRevision, ProjectSessionErrorCode,
    ProjectSessionPortError,
};
use cell_semantics::{SemanticActionRequest, SemanticRequestId, SemanticValue};
use db::{AssetId, ProjectId};
use eui::WidgetId;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 特效表单所属控件与代际租约，用于拒绝旧视图动作。
pub struct EffectViewLease {
    pub owner: WidgetId,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 特效作者来源的项目、资产、项目修订与作者修订身份。
pub struct EffectAuthorVersion {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub author_revision: u64,
}

/// Host 提供的授权特效正文、权限、租约及提交反馈，只供表单投影。
pub struct EffectAuthorFrame<'a> {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub lease: EffectViewLease,
    pub author: Option<&'a ProjectAuthorDocument>,
    pub writable: bool,
    pub pending: bool,
    pub unknown: Option<ProjectCommandId>,
    pub error: Option<&'a str>,
}

#[derive(Clone, Debug)]
/// 冻结原作者版本、视图租约、正文 hash 和完整特效定义的一次确认。
pub struct EffectApplyRequest {
    pub version: EffectAuthorVersion,
    pub lease: EffectViewLease,
    pub original_hash: db::BlobId,
    pub definition: EffectAsset,
}

impl EffectApplyRequest {
    pub fn semantic_request(
        &self,
        request_id: SemanticRequestId,
    ) -> Result<SemanticActionRequest, ProjectSessionPortError> {
        self.definition.validate_committed().map_err(failure)?;
        let bytes = AssetDocument::new(AssetData::Effect(self.definition.clone()))
            .encode()
            .map_err(failure)?;
        Ok(SemanticActionRequest {
            request_id,
            target: scene_editor::effect_root_ref(self.version.asset),
            operation: "effect.replace_document"
                .parse()
                .expect("registered Effect operation"),
            arguments: BTreeMap::from([(
                "effect.document".parse().unwrap(),
                SemanticValue::Text(String::from_utf8(bytes).map_err(failure)?),
            )]),
            expected_revision: Some(self.version.author_revision),
            dry_run: false,
        })
    }
}

pub enum EffectSubmissionResult {
    Applied,
    NoChange,
    Rejected(String),
    Unknown {
        command: ProjectCommandId,
        error: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectVerifyTarget {
    pub project: ProjectId,
    pub asset: AssetId,
    pub lease: EffectViewLease,
    pub command: ProjectCommandId,
}

pub enum EffectAuthorDecision {
    Updated,
    Retry,
    Verify(EffectVerifyTarget),
    Apply(Box<EffectApplyRequest>),
}

fn failure(error: impl std::fmt::Display) -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::InvalidRequest,
        "Effect author",
        error.to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::effects::ops::ParticlePreset;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    #[test]
    fn semantic_request_validates_and_encodes_effect_document() {
        let mut ids = SystemIdGenerator;
        let definition = ParticlePreset::Fountain.build("fountain");
        let bytes = AssetDocument::new(AssetData::Effect(definition.clone()))
            .encode()
            .unwrap();
        let request = EffectApplyRequest {
            version: EffectAuthorVersion {
                project: ids.generate(),
                asset: ids.generate(),
                project_revision: ProjectRevision::new(3),
                author_revision: 4,
            },
            lease: EffectViewLease {
                owner: uuid::Uuid::new_v4(),
                generation: 1,
            },
            original_hash: db::BlobId::for_bytes(&bytes),
            definition,
        };
        let semantic = request.semantic_request(ids.generate()).unwrap();
        assert_eq!(semantic.operation.as_str(), "effect.replace_document");
        assert_eq!(semantic.expected_revision, Some(4));
        assert!(matches!(
            semantic.arguments.get("effect.document"),
            Some(SemanticValue::Text(text)) if !text.is_empty()
        ));
    }
}
