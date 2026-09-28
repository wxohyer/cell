use super::*;
use crate::clipboard::*;

impl UiScene {
    pub fn clipboard_session(&self) -> ClipboardSessionId {
        self.clipboard.session()
    }

    /// Rebind a retained scene when moving it to another platform window.
    pub fn reset_clipboard_session(&mut self) {
        self.clipboard.reset(ClipboardSessionId::new());
        self.clipboard_completions.clear();
    }

    /// Application-owned copies use the same acknowledgement path as editors.
    pub fn request_clipboard_copy(&mut self, text: String) -> ClipboardRequest {
        self.clipboard
            .request(None, ClipboardOperation::Copy, Some(text))
    }

    /// Queue a platform result. It is evaluated after pending input, so a later
    /// focus, selection or text change wins over an asynchronous completion.
    pub fn complete_clipboard(&mut self, completion: ClipboardCompletion) {
        self.clipboard_completions.push(completion);
        self.dirty = true;
    }

    /// A synchronous browser copy event may use this selection only while no
    /// subsequent editing/focus input has been collected by the host.
    pub fn clipboard_offer(&self) -> Option<(ClipboardTarget, ClipboardSnapshot)> {
        let target = self.clipboard_target()?;
        Some((
            target,
            self.with_widget(target.widget, |w| w.clipboard_snapshot())??,
        ))
    }

    fn clipboard_target(&self) -> Option<ClipboardTarget> {
        if !self.window_focused || self.overlay_keyboard_owner.is_some() {
            return None;
        }
        let widget = self.focus.current()?;
        let state = self.widget_index.active_state(widget)?;
        if !state.enabled || !state.visibility.is_visible() {
            return None;
        }
        let snapshot = self.with_widget(widget, |w| w.clipboard_snapshot())??;
        Some(ClipboardTarget {
            widget,
            edit_revision: snapshot.edit_revision,
            focus_generation: self.focus.generation(),
        })
    }

    pub(super) fn resolve_clipboard_intents(&mut self, frame: &mut UiFrame) {
        for intent in std::mem::take(&mut frame.clipboard_intents) {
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
                self.apply_clipboard_completion(request.completion(Ok(Some(text))), frame);
            } else {
                frame.clipboard_requests.push(request);
            }
        }
    }

    pub(super) fn apply_clipboard_completions(&mut self, frame: &mut UiFrame) {
        frame
            .clipboard_reports
            .extend(self.clipboard.take_reports());
        for completion in std::mem::take(&mut self.clipboard_completions) {
            self.apply_clipboard_completion(completion, frame);
        }
    }

    fn apply_clipboard_completion(&mut self, completion: ClipboardCompletion, frame: &mut UiFrame) {
        let current = self.clipboard_target();
        let mut decision = self.clipboard.complete(completion, current);
        if let Some((target, text)) = decision.copied
            && let Some(path) = self.widget_index.active_path(target.widget)
            && let Some(update) = visit_widget_mut_on_path(self.root.as_mut(), path, |widget| {
                widget.clipboard_copy_completed(&text)
            })
        {
            merge_widget_update(frame, update, target.widget);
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
                merge_widget_update(frame, update, edit.target.widget);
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
                            merge_widget_update(frame, update, path[len - 1]);
                        }
                    }
                }
                frame.event_paint_requested = true;
                self.dirty = true;
            } else {
                decision.report.status =
                    ClipboardStatus::Rejected(ClipboardRejection::TargetUnavailable);
            }
        }
        frame.clipboard_reports.push(decision.report);
    }
}
