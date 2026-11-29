//! 将已接受修改的精确节点切片同步到可丢弃的保留式展示。
//! 作者修订与后续写入仍以 ProjectSession 为权威。
use cell_project::ProjectRevision;
use db::{AssetId, ProjectId};
use ui_editor::layout_document::{ChildLink, UiLayoutNode};

#[derive(Clone, Debug)]
/// 一个节点在已接受修改前后的完整值，供展示层核对并安装局部补丁。
pub struct UiPropertyNodePatch {
    pub before: UiLayoutNode,
    pub after: UiLayoutNode,
}

impl UiPropertyNodePatch {
    pub(crate) fn local_structure(&self) -> bool {
        self.before.id == self.after.id
            && self.before.tag == self.after.tag
            && self.before.resource_instance == self.after.resource_instance
            && self.before.children.len() == self.after.children.len()
            && self
                .before
                .children
                .iter()
                .zip(&self.after.children)
                .all(|(old, new)| old.child == new.child && old.public_slot == new.public_slot)
    }

    pub(crate) fn slots_changed(&self) -> impl Iterator<Item = (&ChildLink, &ChildLink)> {
        self.before
            .children
            .iter()
            .zip(&self.after.children)
            .filter(|(old, new)| old.slot != new.slot)
    }

    pub(crate) fn properties_changed(&self) -> bool {
        self.before.name != self.after.name
            || self.before.text != self.after.text
            || self.before.visible != self.after.visible
            || self.before.attributes != self.after.attributes
    }
}

#[derive(Clone, Debug)]
/// 绑定项目、资产、作者修订和编辑游标的属性回执，不代替正式命令结果。
pub struct UiPropertyReceipt {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub before_revision: u64,
    pub after_revision: u64,
    pub before_cursor: cell_project::ProjectEditCursor,
    pub after_cursor: cell_project::ProjectEditCursor,
    pub nodes: Vec<UiPropertyNodePatch>,
}
