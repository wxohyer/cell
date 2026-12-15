//! 场景项目适配器门面：声明 SceneProjectAdapter 与资源槽位子模块，并聚合文档操作、领域适配、请求应用与投影引用子模块。

use std::collections::BTreeMap;

use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult, ProjectErrorCode,
};
use cell_semantics::{
    SemanticActionRequest, SemanticIdentity, SemanticName, SemanticNode, SemanticOrigin,
    SemanticPath, SemanticProperty, SemanticRef, SemanticRelation, SemanticSnapshot, SemanticState,
    SemanticValue,
};
use db::{AssetId, AssetKind};

use cell_3d::document::{
    CameraProjection, SceneComponent, SceneComponentId, SceneComponentKind, SceneDocument,
    SceneEntity, SceneEntityId, SceneTransform, SceneValue,
};

#[path = "asset_slots.rs"]
mod asset_slots;

#[derive(Default)]
pub struct SceneProjectAdapter {
    pub(crate) environment: blueprint_editor::BlueprintDefinitionEnvironment,
}


mod document_ops;
mod domain_adapter;
mod projection_and_refs;
mod request_apply;

#[cfg(test)]
mod contract_tests;

pub use projection_and_refs::{component_ref, entity_ref, scene_root_ref};
pub(crate) use projection_and_refs::{argument_text, target_component, target_entity, target_parent};
use projection_and_refs::{
    adapter_error, argument, argument_asset, argument_assets, argument_entities, argument_integer,
    argument_number, asset, author_value, boolean, component_node, entity_node, invalid, name,
    number, scene_root_node, scene_value, text, validate_reference,
};
pub(crate) use request_apply::{
    initial_transform_from_request, light_arguments, reparent_scene_entities,
};
use request_apply::apply_request;
