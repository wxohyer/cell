use super::*;
use crate::clipboard::*;

// 同步剪贴板事件可能先于下一帧索引重建。只沿原焦点路径访问当前活动子节点，
// 不通过 visit_all_children 读取已隐藏、折叠或切到后台的保留编辑器。
fn active_clipboard_snapshot(widget: &dyn Widget, path: &[WidgetId]) -> Option<ClipboardSnapshot> {
    let (&id, rest) = path.split_first()?;
    if widget.id() != id || !widget.visibility().is_visible() || !widget.is_enabled() {
        return None;
    }
    let Some(&next) = rest.first() else {
        return widget.clipboard_snapshot();
    };
    let mut snapshot = None;
    widget.visit_children(&mut |child| {
        if child.id() == next {
            snapshot = active_clipboard_snapshot(child, rest);
        }
    });
    snapshot
}

impl UiScene {
    pub fn clipboard_session(&self) -> ClipboardSessionId {
        self.clipboard.session()
    }

    /// 将保留场景移动到另一平台窗口时重新绑定剪贴板会话。
    pub fn reset_clipboard_session(&mut self) {
        self.clipboard.reset(ClipboardSessionId::new());
        self.clipboard_completions.clear();
    }

    /// 应用拥有的复制与编辑控件使用同一确认路径。
    pub fn request_clipboard_copy(&mut self, text: String) -> ClipboardRequest {
        self.clipboard
            .request(None, ClipboardOperation::Copy, Some(text))
    }

    /// 将平台结果排队，在待处理输入之后评估，
    /// 使后续焦点、选择或文本变化优先于异步完成。
    pub fn complete_clipboard(&mut self, completion: ClipboardCompletion) {
        self.clipboard_completions.push(completion);
        self.dirty = true;
    }

    /// 仅在宿主尚未收集后续编辑/焦点输入时，
    /// 同步浏览器复制事件才能使用该选区。
    pub fn clipboard_offer(&self) -> Option<(ClipboardTarget, ClipboardSnapshot)> {
        if !self.window_focused || self.overlay_keyboard_owner.is_some() {
            return None;
        }
        let widget = self.focus.current()?;
        let state = self.widget_index.active_state(widget)?;
        if !state.enabled || !state.visibility.is_visible() {
            return None;
        }
        let path = self.widget_index.active_path(widget)?;
        if self.widget_paths_dirty {
            if count_widget_matches(self.root(), widget) != 1 {
                return None;
            }
        } else if self.widget_index.all_path(widget)? != path {
            return None;
        }
        let snapshot = active_clipboard_snapshot(self.root(), path)?;
        let target = ClipboardTarget {
            widget,
            edit_revision: snapshot.edit_revision,
            focus_generation: self.focus.generation(),
        };
        Some((target, snapshot))
    }

    fn clipboard_target(&self) -> Option<ClipboardTarget> {
        self.clipboard_offer().map(|(target, _)| target)
    }

    pub(super) fn resolve_clipboard_intents(
        &mut self,
        frame: &mut UiFrame,
        scratch: &mut FrameRoutingScratch,
    ) {
        for intent in std::mem::take(&mut scratch.clipboard_intents) {
            let target = self.clipboard_target().filter(|target| {
                target.widget == intent.source && target.edit_revision == intent.edit_revision
            });
            if intent.operation != ClipboardOperation::Copy && target.is_none() {
                continue;
            }
            let target = if intent.operation == ClipboardOperation::Copy {
                Some(ClipboardTarget {
                    widget: intent.source,
                    edit_revision: intent.edit_revision,
                    focus_generation: self.focus.generation(),
                })
            } else {
                target
            };
            let payload = intent.text;
            let text = (intent.operation != ClipboardOperation::Paste)
                .then(|| payload.clone())
                .flatten();
            let request = self.clipboard.request(target, intent.operation, text);
            if intent.operation == ClipboardOperation::Paste
                && let Some(text) = payload
            {
                self.apply_clipboard_completion(request.completion(Ok(Some(text))), frame, scratch);
            } else {
                frame.clipboard_requests.push(request);
            }
        }
    }

    pub(super) fn apply_clipboard_completions(
        &mut self,
        frame: &mut UiFrame,
        scratch: &mut FrameRoutingScratch,
    ) {
        frame
            .clipboard_reports
            .extend(self.clipboard.take_reports());
        for completion in std::mem::take(&mut self.clipboard_completions) {
            self.apply_clipboard_completion(completion, frame, scratch);
        }
    }

    fn apply_clipboard_completion(
        &mut self,
        completion: ClipboardCompletion,
        frame: &mut UiFrame,
        scratch: &mut FrameRoutingScratch,
    ) {
        let current = self.clipboard_target();
        let mut decision = self.clipboard.complete(completion, current);
        if let Some((target, text)) = decision.copied
            && let Some(path) = self.widget_index.active_path(target.widget)
            && let Some(update) = visit_widget_mut_on_path(self.root.as_mut(), path, |widget| {
                widget.clipboard_copy_completed(&text)
            })
        {
            merge_widget_update(frame, scratch, update, target.widget);
            self.dirty = true;
        }
        if let Some(edit) = decision.edit {
            let applied = self
                .widget_index
                .active_path(edit.target.widget)
                .and_then(|path| {
                    visit_widget_mut_on_path(self.root.as_mut(), path, |widget| {
                        let snapshot = widget.clipboard_snapshot()?;
                        let allowed = match edit.operation {
                            ClipboardOperation::Cut => snapshot.can_cut,
                            ClipboardOperation::Paste => snapshot.can_paste,
                            ClipboardOperation::Copy => false,
                        };
                        allowed
                            .then(|| widget.apply_clipboard_edit(&edit))
                            .flatten()
                    })
                    .flatten()
                });
            if let Some(update) = applied {
                merge_widget_update(frame, scratch, update, edit.target.widget);
                if let Some(path) = self
                    .widget_index
                    .active_path(edit.target.widget)
                    .map(<[_]>::to_vec)
                {
                    for len in (1..path.len()).rev() {
                        if let Some(update) =
                            visit_widget_mut_on_path(self.root.as_mut(), &path[..len], |widget| {
                                widget.descendant_clipboard_edited(edit.target.widget)
                            })
                        {
                            merge_widget_update(frame, scratch, update, path[len - 1]);
                        }
                    }
                }
                scratch.event_paint_requested = true;
                self.dirty = true;
            } else {
                decision.report.status =
                    ClipboardStatus::Rejected(ClipboardRejection::TargetUnavailable);
            }
        }
        frame.clipboard_reports.push(decision.report);
    }
}
