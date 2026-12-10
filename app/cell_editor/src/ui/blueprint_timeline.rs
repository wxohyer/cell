//! 蓝图时间轴底部面板停靠宿主（`BlueprintTimelineDock`）。
//!
//! 在用户双击画布上的 Timeline 节点或点击属性检查器「打开时间轴编辑器」时，
//! 将 `BlueprintTimelinePanel` 作为独立页签挂载到底部面板（`WorkbenchRegion::Panel`）。
//! 所有修改通过标准的 `BlueprintEditAction::SetProperty("blueprint.timeline")` 提交，
//! 因此纯蓝图、场景内嵌蓝图、UI 内嵌蓝图与预制体内嵌蓝图共享同一编辑路径。

use super::CellEditor;
use blueprint_editor::NodeId;
use blueprint_editor_frontend::blueprint_actions::{BlueprintEditAction, BlueprintEditContext};
use blueprint_editor_frontend::timeline_panel::BlueprintTimelineHandle;
use eui_components::{ActivityIcon, SideBarHost, SideBarPage, WorkbenchRegion};

const BLUEPRINT_TIMELINE_PAGE: &str = "blueprint-timeline";

pub(super) struct BlueprintTimelineDock {
    handle: BlueprintTimelineHandle,
    detached: Option<SideBarPage>,
    previous_key: Option<String>,
}

impl BlueprintTimelineDock {
    pub(super) fn new() -> Self {
        let handle = BlueprintTimelineHandle::new();
        let page = SideBarPage::new(
            BLUEPRINT_TIMELINE_PAGE,
            "时间轴",
            Box::new(handle.widget()),
        )
        .with_icon(ActivityIcon::reference(cell_icons::builtin::editor::DELAY))
        .with_movable(false);
        Self {
            handle,
            detached: Some(page),
            previous_key: None,
        }
    }

    pub(super) fn take_pending_edit(&self) -> Option<BlueprintEditAction> {
        self.handle.take_pending_edit()
    }

    pub(super) fn take_close_requested(&self) -> bool {
        self.handle.take_close_requested()
    }

    fn is_attached(&self) -> bool {
        self.detached.is_none()
    }
}

impl CellEditor {
    /// 打开并聚焦底部面板中的「时间轴」编辑页签。
    pub(super) fn open_blueprint_timeline(
        &mut self,
        context: BlueprintEditContext,
        node: NodeId,
    ) {
        let Some((resolved_ctx, title, serialized, read_only)) = self
            .blueprint_views
            .timeline_node_snapshot(context.view_key(), node)
        else {
            return;
        };
        self.blueprint_timeline
            .handle
            .open(resolved_ctx, node, title, &serialized, read_only);
        self.attach_blueprint_timeline_page();
        self.blueprint_timeline
            .handle
            .invalidate_view(self.declarative.runtime_mut().scene_mut());
    }

    /// 关闭并卸载底部面板中的「时间轴」编辑页签，恢复先前的底部页签。
    pub(super) fn close_blueprint_timeline(&mut self) {
        self.blueprint_timeline.handle.clear();
        if !self.blueprint_timeline.is_attached() {
            return;
        }
        let dock = &mut self.blueprint_timeline;
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.panel, |widget| {
                let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
                let was_active = host.active_key() == Some(BLUEPRINT_TIMELINE_PAGE);
                if let Some(page) = host.remove_page(BLUEPRINT_TIMELINE_PAGE) {
                    dock.detached = Some(page);
                }
                if was_active && let Some(prev) = dock.previous_key.as_deref() {
                    host.set_active_key(prev);
                }
                dock.previous_key = None;
            });
    }

    /// 同步当前已打开的时间轴编辑器与画布作者状态（处理撤销/重做、删除节点、切换蓝图图）。
    pub(super) fn sync_blueprint_timeline(&mut self) -> bool {
        if !self.blueprint_timeline.is_attached() {
            return false;
        }
        let Some((graph, node)) = self.blueprint_timeline.handle.target() else {
            self.close_blueprint_timeline();
            return true;
        };
        if let Some((ctx, title, serialized, read_only)) =
            self.blueprint_views.timeline_node_snapshot(graph, node)
        {
            if self
                .blueprint_timeline
                .handle
                .sync(ctx, node, title, &serialized, read_only)
            {
                self.blueprint_timeline
                    .handle
                    .invalidate_view(self.declarative.runtime_mut().scene_mut());
                return true;
            }
            return false;
        }
        if !self.blueprint_timeline_target_still_alive(graph, node) {
            self.close_blueprint_timeline();
            return true;
        }
        // 同一张蓝图处于瞬态重读 / Busy / 呈现态暂失效窗口（如编辑动态引脚轨道、撤销/重做、
        // 保存重读或试跑暂挂）时保留时间轴页签，仅临时锁定为只读，待权威快照恢复后自动同步。
        if self.blueprint_timeline.handle.set_read_only(true) {
            self.blueprint_timeline
                .handle
                .invalidate_view(self.declarative.runtime_mut().scene_mut());
            return true;
        }
        false
    }

    fn blueprint_timeline_target_still_alive(
        &self,
        graph: blueprint_editor_frontend::blueprint_actions::BlueprintGraphViewKey,
        node: NodeId,
    ) -> bool {
        if self.project_controller.current_project_id() != Some(graph.project)
            || self
                .project_controller
                .active_document()
                .map(|(asset, _)| asset)
                != Some(graph.asset)
            || !self.author_surface_is_blueprint()
        {
            return false;
        }
        if self
            .project_controller
            .blueprint_graph_target()
            .is_some_and(|target| target != graph.graph)
        {
            return false;
        }
        if let Some(snapshot) = self.project_controller.blueprint_snapshot()
            && snapshot.project == graph.project
            && snapshot.asset == graph.asset
            && snapshot.graph == graph.graph
        {
            return snapshot
                .document
                .node(node)
                .is_some_and(|target| target.template == blueprint_editor::NodeTemplate::Timeline);
        }
        true
    }

    fn attach_blueprint_timeline_page(&mut self) {
        let dock = &mut self.blueprint_timeline;
        let already_attached = dock.is_attached();
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.panel, |widget| {
                let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
                if !already_attached {
                    dock.previous_key = host.active_key().map(str::to_owned);
                    let index = host.pages().len();
                    if let Some(page) = dock.detached.take() {
                        host.insert_page(index, page);
                    }
                }
                host.set_active_key(BLUEPRINT_TIMELINE_PAGE);
            });
        self.set_project_panel_collapsed(false);
        self.with_workbench_mut(|w| w.set_region_visible(WorkbenchRegion::Panel, true));
    }
}
