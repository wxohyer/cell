//! CellEditor 应用运行调试同步、检查器与辅助查询实现。

use super::*;

impl CellEditor {
    pub(in super::super) fn application_clipboard_context(
        &self,
    ) -> Option<(
        eui::ClipboardSessionId,
        eui::ClipboardTarget,
        eui::ClipboardSnapshot,
    )> {
        if self.declarative.runtime().scene().focused_widget() != self.application_run_ui.view {
            return None;
        }
        let shared = self.application_run_ui.shared.borrow();
        let live = shared.as_ref()?;
        if live.bounds.width() <= 0.
            || live.bounds.height() <= 0.
            || !live.authorized
            || !live.surface_visible
            || !live.window_focused
            || live.run.observe().state != RunState::Running
        {
            return None;
        }
        let root = live.focused?;
        let owner = live.host.effective_focused_owner(root).unwrap_or(root);
        live.host.driver(owner).ok()?.clipboard_context()
    }
    pub(in super::super) fn complete_application_clipboard(
        &mut self,
        completion: &eui::ClipboardCompletion,
    ) -> bool {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let Some(live) = shared.as_mut() else {
            return false;
        };
        if live.bounds.width() <= 0.
            || live.bounds.height() <= 0.
            || !live.authorized
            || !live.surface_visible
            || !live.window_focused
            || live.run.observe().state != RunState::Running
            || self.declarative.runtime().scene().focused_widget() != self.application_run_ui.view
        {
            return false;
        }
        let Some(root) = live.focused else {
            return false;
        };
        let owner = live.host.effective_focused_owner(root).unwrap_or(root);
        let Ok(driver) = live.host.driver_mut(owner) else {
            return false;
        };
        if driver.scene().clipboard_session() != completion.session {
            return false;
        }
        if driver
            .complete_clipboard(completion.clone())
            .unwrap_or(false)
        {
            live.flush_input = true;
        }
        true
    }
    pub(in super::super) fn finish_application_input_batch(&mut self) {
        let navigation_warning = self.application_run_ui.view.and_then(|view| {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(view, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<crate::application_run_surface::ApplicationRunSurface>()
                        .and_then(|surface| {
                            surface.finish_input_batch();
                            surface.take_navigation_warning()
                        })
                })
                .flatten()
        });
        if let Some(warning) = navigation_warning {
            self.show_application_prompt(format!("运行视图操作失败：{warning}"));
        }
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            let owners = live
                .host
                .renderables()
                .into_iter()
                .map(|entry| entry.owner)
                .chain(live.host.world_ui_owners())
                .map(|owner| live.host.effective_focused_owner(owner).unwrap_or(owner))
                .collect::<std::collections::BTreeSet<_>>();
            for owner in owners {
                let _ = live.host.finish_input_batch(owner);
            }
        }
    }
    pub(in super::super) fn merge_application_platform(&mut self, frame: &mut UiFrame) {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let Some(live) = shared.as_mut() else {
            return;
        };
        let mut platform = std::mem::take(&mut live.platform);
        if live.bounds.width() > 0.
            && live.bounds.height() > 0.
            && live.authorized
            && live.surface_visible
            && live.window_focused
            && self.declarative.runtime().scene().focused_widget() == self.application_run_ui.view
            && live.run.observe().state == RunState::Running
        {
            frame.ime_position = platform.ime_position;
            if platform.cursor_icon.is_some() {
                frame.cursor_icon = platform.cursor_icon;
            }
            frame
                .clipboard_requests
                .append(&mut platform.clipboard_requests);
            if platform.clipboard_text.is_some() {
                frame.clipboard_text = platform.clipboard_text;
            }
        }
        frame.animations_active |= platform.animations_active;
    }
}

impl CellEditor {
    pub(super) fn apply_application_focus_intents(&mut self) {
        let mut focus_outer = None;
        let mut shared = self.application_run_ui.shared.borrow_mut();
        if let Some(live) = shared.as_mut() {
            let intents = if live.authorized || live.run.observe().state != RunState::Running {
                live.host.take_focus_intents()
            } else {
                Vec::new()
            };
            let outer_focus = self.declarative.runtime().scene().focused_widget();
            if live.authorized
                && live.surface_visible
                && live.window_focused
                && live.run.observe().state == RunState::Running
                && (outer_focus.is_none() || outer_focus == self.application_run_ui.view)
            {
                for intent in intents {
                    if live.host.input_lease(intent.owner).ok() != Some(intent) {
                        continue;
                    }
                    if let Some(previous) = live.focused.filter(|owner| *owner != intent.owner) {
                        let _ = live.host.blur_owner(previous);
                    }
                    if let Ok(driver) = live.host.driver_mut(intent.owner)
                        && driver.set_host_focus(true).is_err()
                    {
                        continue;
                    }
                    live.focused = Some(intent.owner);
                    focus_outer = self.application_run_ui.view;
                }
            }
        }
        drop(shared);
        if let Some(view) = focus_outer {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .request_focus(view);
        }
    }
}

impl CellEditor {
    pub(in super::super) fn application_input_owned(&self) -> bool {
        self.application_run_ui
            .view
            .is_some_and(|view| self.declarative.runtime().scene().focused_widget() == Some(view))
            && self
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .is_some_and(|live| {
                    live.surface_visible || self.application_run_ui.graph_trial_canvas_visible()
                })
    }
}

/// A transient writer lock is retryable only for this bounded immutable read.
/// The caller retains the original ProjectRevision and compares the first cursor.

impl CellEditor {
    /// GUI and Bridge revoke the same current Run capability. This only
    /// reduces runtime authority; it never writes or undoes author content.
    pub(in super::super) fn revoke_application_library_diagnostics(
        &mut self,
        run: ::blueprint::RunId,
        expected_generation: u64,
    ) -> Result<(), String> {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().ok_or("运行已结束，未撤销其他运行的权限")?;
        let observation = live.run.observe();
        if observation.run != run
            || !matches!(observation.state, RunState::Running | RunState::Paused)
        {
            return Err("运行身份已改变，未撤销其他运行的权限".into());
        }
        live.host
            .revoke_diagnostics(expected_generation)
            .map_err(|error| error.to_string())?;
        self.run_output
            .set_library_progress(Some(live.host.diagnostic_snapshot(run, observation.state)));
        self.application_run_ui.request_runtime_progress();
        Ok(())
    }
}

impl CellEditor {
    /// Original current Run and generation are shared by GUI and Bridge controls.
    pub(in super::super) fn revoke_application_ui_value(
        &mut self,
        run: ::blueprint::RunId,
        expected: u64,
    ) -> Result<(), String> {
        self.revoke_application_object_access(run, expected, None)
    }
    pub(in super::super) fn revoke_application_scene_animator(
        &mut self,
        run: ::blueprint::RunId,
        expected: u64,
        access: crate::application_runtime_host::SceneAnimatorAccess,
    ) -> Result<(), String> {
        self.revoke_application_object_access(run, expected, Some(access))
    }
    pub(super) fn revoke_application_object_access(
        &mut self,
        run: ::blueprint::RunId,
        expected: u64,
        animator: Option<crate::application_runtime_host::SceneAnimatorAccess>,
    ) -> Result<(), String> {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().ok_or("对象函数运行已结束")?;
        let observation = live.run.observe();
        if observation.run != run
            || !matches!(observation.state, RunState::Running | RunState::Paused)
        {
            return Err("对象函数运行身份已改变".into());
        }
        let (revoked, changed) = if let Some(access) = animator {
            let before = live.host.scene_animator_snapshot(run, observation.state);
            let revoked = live.host.revoke_scene_animator(run, expected, access);
            let after = live.host.scene_animator_snapshot(run, observation.state);
            let changed = revoked.is_ok() || before != after;
            if changed {
                self.run_output.set_library_animator_access(after);
            }
            (revoked, changed)
        } else {
            let before = live.host.ui_value_snapshot(run, observation.state);
            let revoked = live.host.revoke_ui_value(run, expected);
            let after = live.host.ui_value_snapshot(run, observation.state);
            let changed = revoked.is_ok() || before != after;
            if changed {
                self.run_output.set_library_ui_access(after);
            }
            (revoked, changed)
        };
        // A pending data demand may already contain an authorized Query result.
        // Recheck that demand on its next slice, without erasing committed values.
        // Generation exhaustion also closes the grant before returning an error.
        let invalidated = changed.then(|| live.run.session_mut().notify_library_query_changed());
        if changed {
            self.application_run_ui.request_runtime_progress();
        }
        drop(shared);
        if let Some(Err(error)) = invalidated {
            // Revocation must remain effective even when a checked epoch cannot
            // advance. Retire the original Run rather than resume a stale demand.
            let message = format!("对象函数权限已撤销，查询缓存失效失败，运行已终止：{error}");
            self.stop_application_run();
            self.run_output.fail(&message);
            return Err(message);
        }
        revoked.map_err(|error| error.to_string())
    }
}

impl CellEditor {
    pub(in super::super) fn revoke_application_public_number(
        &mut self,
        run: ::blueprint::RunId,
        expected: u64,
        access: crate::application_runtime_host::PublicNumberAccess,
    ) -> Result<(), String> {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().ok_or("公开属性函数运行已结束")?;
        let observation = live.run.observe();
        if observation.run != run
            || !matches!(observation.state, RunState::Running | RunState::Paused)
        {
            return Err("公开属性函数运行身份已改变".into());
        }
        let before = live.host.public_number_snapshot(run, observation.state);
        let revoked = live.host.revoke_public_number(run, expected, access);
        let after = live.host.public_number_snapshot(run, observation.state);
        let changed = revoked.is_ok() || before != after;
        let invalidated = changed.then(|| live.run.session_mut().notify_library_query_changed());
        if changed {
            self.run_output.set_library_public_number_access(after);
            self.application_run_ui.request_runtime_progress();
        }
        drop(shared);
        if let Some(Err(error)) = invalidated {
            let message = format!("公开属性函数权限已撤销，查询缓存失效失败，运行已终止：{error}");
            self.stop_application_run();
            self.run_output.fail(&message);
            return Err(message);
        }
        revoked.map_err(|error| error.to_string())
    }
}
