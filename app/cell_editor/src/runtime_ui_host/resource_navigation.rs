//! Keyboard focus follows actual retained focus order and mounted proxy edges.
use super::resource_input::Target;
use super::*;
impl RuntimeUiHost {
    fn navigation_entries(
        &self,
        target: Target,
        depth: usize,
        out: &mut Vec<(Target, eui::WidgetId)>,
    ) -> Result<()> {
        if depth > self.limits.depth || out.len() > self.limits.nodes {
            return Err(RuntimeUiHostError::Budget);
        }
        let record = self.record(target.owner)?;
        if record.close_pending {
            return Ok(());
        }
        let scene = record
            .driver
            .view_scene(target.view)
            .ok_or(RuntimeUiHostError::InvalidHandle)?;
        for widget in scene.navigation_focus_order() {
            let resource = self.ui.iter().find_map(|(owner, record)| {
                let mount = record.internal_mount.as_ref()?;
                (mount.parent == target.owner
                    && !record.close_pending
                    && mount.view.widget_id() == Some(widget))
                .then_some(Target {
                    owner: *owner,
                    view: record.driver.main_view(),
                })
            });
            let content = self
                .content_mounts
                .values()
                .find(|mount| {
                    mount.resource_owner == target.owner
                        && mount.host_view == target.view
                        && mount.view.widget_id() == Some(widget)
                })
                .map(|mount| Target {
                    owner: mount.caller,
                    view: mount.root,
                });
            if let Some(child) = resource.or(content) {
                self.navigation_entries(child, depth + 1, out)?;
            } else {
                out.push((target, widget));
            }
        }
        Ok(())
    }
    pub(super) fn navigate_resource_focus(
        &mut self,
        session: &mut RunSession,
        root: OwnerHandle,
        direction: input::UiFocusNavigation,
    ) -> Result<RuntimeUiFrame> {
        let focused = self
            .effective_focused_owner(root)
            .map(|owner| self.current_target(owner))
            .transpose()?;
        let modal = focused.filter(|target| {
            self.record(target.owner)
                .ok()
                .and_then(|record| record.driver.view_scene(target.view))
                .is_some_and(|scene| scene.navigation_modal_scope().is_some())
        });
        let mut entries = Vec::new();
        self.navigation_entries(modal.unwrap_or(self.main_target(root)?), 0, &mut entries)?;
        let current = focused.and_then(|target| {
            self.record(target.owner)
                .ok()
                .and_then(|record| record.driver.view_scene(target.view))
                .and_then(|scene| scene.focused_widget())
                .map(|widget| (target, widget))
        });
        let index = current.and_then(|current| entries.iter().position(|entry| *entry == current));
        let selected = match (direction, index) {
            (input::UiFocusNavigation::Next, Some(index)) => entries
                .get(index + 1)
                .copied()
                .or_else(|| modal.and_then(|_| entries.first().copied())),
            (input::UiFocusNavigation::Previous, Some(index)) => index
                .checked_sub(1)
                .and_then(|index| entries.get(index).copied())
                .or_else(|| modal.and_then(|_| entries.last().copied())),
            (input::UiFocusNavigation::Next, None) => entries.first().copied(),
            (input::UiFocusNavigation::Previous, None) => entries.last().copied(),
        };
        let Some((target, widget)) = selected else {
            return Ok(RuntimeUiFrame {
                frame: eui::UiFrame::default(),
                events: Vec::new(),
                navigation_consumed: false,
            });
        };
        self.focus_leaf(root, Some(target))?;
        self.retire_internal_capture(|captured_root, _| captured_root == root);
        let mut frame = self
            .record_mut(target.owner)?
            .driver
            .focus_keyboard_widget_view(target.view, widget)
            .map_err(|error| RuntimeUiHostError::Driver(error.to_string()))?;
        self.route_frame_events(session, target.owner, &frame)?;
        let offset = self.target_rect(target, 0)?.min;
        frame.frame.ime_position = frame.frame.ime_position.map(|point| point + offset);
        frame.navigation_consumed = true;
        self.refresh_resource_views(root)?;
        frame.frame.mesh = self.record(root)?.driver.cached_mesh();
        Ok(frame)
    }
}
