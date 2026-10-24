//! Settings-specific view intents; confirmed changes enter ProjectController once.
use super::*;
fn selection(action: &UiAction) -> Option<&str> {
    match &action.value {
        UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        }
        | UiActionValue::Text(key) => Some(key),
        _ => None,
    }
}
impl CellEditor {
    fn settings_tab_action(&self, action: &UiAction) -> bool {
        let Some(key) = self.project_settings.key.as_deref() else {
            return false;
        };
        if !matches!(
            action.kind,
            UiActionKind::SelectionChanged | UiActionKind::CloseRequested
        ) || selection(action) != Some(key)
        {
            return false;
        }
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.editor_documents.tabs, |w| {
                if action.source == self.editor_documents.tabs {
                    return action.kind == UiActionKind::SelectionChanged
                        && w.as_any()
                            .downcast_ref::<WorkbenchViewGrid>()
                            .is_some_and(|grid| grid.active_view_key() == Some(key));
                }
                let mut valid = false;
                w.visit_all_children(&mut |child| {
                    if child.id() == action.source
                        && let Some(tabs) = child.as_any().downcast_ref::<eui::TabView>()
                    {
                        valid = tabs.pages().iter().any(|page| page.key() == Some(key));
                    }
                });
                valid
            })
            .unwrap_or(false)
    }
    fn reject_settings_activation(&mut self) {
        if let Some((project, (asset, _))) = self
            .project_controller
            .current_project_id()
            .zip(self.project_controller.active_document())
        {
            let key = format!("{project}/{asset}");
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.editor_documents.tabs,
                |w| {
                    let grid = w.as_any_mut().downcast_mut::<WorkbenchViewGrid>().unwrap();
                    if let Some(group) = grid
                        .snapshot()
                        .groups
                        .iter()
                        .find(|group| group.view_order.contains(&key))
                    {
                        grid.set_active_view(&group.key, &key);
                    }
                },
            );
        }
        self.with_workbench_mut(|w| {
            w.chrome_mut().status_left = "请先确认当前编辑并等待操作完成".into()
        });
    }
    pub(in crate::ui) fn handle_settings_command(&mut self, command: CellEditorCommand) -> bool {
        if !self.project_settings.opened {
            return false;
        }
        if command == CellEditorCommand::SaveProject && self.settings_tab_active() {
            self.save_project_settings(None);
            return true;
        }
        if matches!(
            command,
            CellEditorCommand::NewProject
                | CellEditorCommand::OpenProject
                | CellEditorCommand::ImportProject
                | CellEditorCommand::UpgradeProjectFormat
                | CellEditorCommand::RecoverProjectFormat
        ) && self.project_settings.dirty()
        {
            self.activate_settings_tab();
            self.show_settings_confirmation(ConfirmIntent::Command(command));
            return true;
        }
        false
    }
    pub(in crate::ui) fn handle_project_settings_action(&mut self, action: &UiAction) -> bool {
        if !self.project_settings.opened {
            return false;
        }
        if action.source == self.ids.project_settings_modal
            && action.kind == UiActionKind::Dismissed
            && self.project_settings.confirmation.is_some()
        {
            self.pending_recent_project = None;
            self.pending_settings_navigation = None;
            self.hide_settings_confirmation();
            return true;
        }
        if let Some((intent, ids, _)) = &self.project_settings.confirmation {
            let intent = *intent;
            let ids = *ids;
            if action.kind != UiActionKind::Activated {
                return false;
            }
            if action.source == ids.cancel {
                self.pending_recent_project = None;
                self.pending_settings_navigation = None;
                self.hide_settings_confirmation();
                return true;
            }
            if action.source == ids.save {
                self.hide_settings_confirmation();
                match intent {
                    ConfirmIntent::Reload => {
                        self.discard_settings_draft();
                        self.query_settings_again();
                    }
                    ConfirmIntent::Close => self.save_project_settings(Some(AfterWrite::Close)),
                    ConfirmIntent::Command(command) => {
                        self.save_project_settings(Some(AfterWrite::Command(command)))
                    }
                }
                return true;
            }
            if action.source == ids.discard
                && matches!(intent, ConfirmIntent::Close | ConfirmIntent::Command(_))
            {
                self.hide_settings_confirmation();
                self.discard_settings_draft();
                match intent {
                    ConfirmIntent::Close => self.close_project_settings(),
                    ConfirmIntent::Command(command) => {
                        self.finish_settings_intent(AfterWrite::Command(command))
                    }
                    _ => {}
                }
                return true;
            }
            return false;
        }
        if self.settings_tab_action(action) {
            if action.kind == UiActionKind::CloseRequested {
                if let Some(write) = self.project_settings.writing.as_mut() {
                    write.after = Some(AfterWrite::Close);
                } else if self.project_settings.dirty() {
                    self.activate_settings_tab();
                    self.show_settings_confirmation(ConfirmIntent::Close);
                } else {
                    self.close_project_settings();
                }
            } else if self.current_live_gate_without_settings()
                != super::application_run::AuthorStartGate::Ready
            {
                self.reject_settings_activation();
            } else {
                self.reconcile_project_settings_tab();
            }
            return true;
        }
        if action.source == self.editor_documents.tabs
            && action.kind == UiActionKind::Moved
            && self.settings_tab_active()
        {
            self.reconcile_project_settings_tab();
            return true;
        }
        let Some(ids) = self.project_settings.form else {
            return false;
        };
        if action.source == ids.navigation && action.kind == UiActionKind::SelectionChanged {
            if let Some(key) = selection(action) {
                if matches!(key, "basic" | "entry") {
                    self.set_settings_page(key);
                } else {
                    let current = self
                        .declarative
                        .runtime()
                        .scene()
                        .with_widget(ids.pages, |w| {
                            w.as_any()
                                .downcast_ref::<eui::TabView>()
                                .unwrap()
                                .active_key()
                                .map(str::to_owned)
                        })
                        .flatten();
                    if let Some(current) = current {
                        self.set_settings_page(&current);
                    }
                }
            }
            return true;
        }
        if action.source == ids.raytracing_enabled && action.kind == UiActionKind::ValueChanged {
            if self.settings_fields_editable()
                && let UiActionValue::Bool(value) = action.value
                && let Some(draft) = self.project_settings.draft.as_mut()
            {
                draft.raytracing_enabled = value;
            }
            self.sync_project_settings_form();
            return true;
        }
        if [ids.name, ids.author, ids.description, ids.version].contains(&action.source)
            && action.kind == UiActionKind::ValueChanged
        {
            if self.settings_fields_editable()
                && let UiActionValue::Text(value) = &action.value
                && let Some(draft) = self.project_settings.draft.as_mut()
            {
                if action.source == ids.name {
                    draft.name = value.clone();
                } else if action.source == ids.author {
                    draft.author = value.clone();
                } else if action.source == ids.version {
                    draft.version = value.clone();
                } else {
                    draft.description = value.clone();
                }
            }
            self.sync_project_settings_form();
            return true;
        }
        if [ids.choice, ids.icon].contains(&action.source)
            && action.kind == UiActionKind::SelectionChanged
        {
            if self.settings_fields_editable()
                && let Some(value) = selection(action)
            {
                if action.source == ids.icon {
                    if matches!(value, "cube" | "book" | "simulation" | "presentation")
                        && let Some(draft) = self.project_settings.draft.as_mut()
                    {
                        draft.icon = value.into();
                    }
                } else if value == "none" {
                    if let Some(draft) = self.project_settings.draft.as_mut() {
                        draft.main = None;
                    }
                } else if let Some(asset) = self
                    .project_settings
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.assets.iter().find(|a| a.asset.to_string() == value))
                    .map(|a| a.asset)
                    && let Some(draft) = self.project_settings.draft.as_mut()
                {
                    draft.main = Some(asset);
                }
            }
            self.sync_project_settings_form();
            return true;
        }
        if action.kind != UiActionKind::Activated {
            return false;
        }
        if action.source == ids.apply {
            self.save_project_settings(None);
        } else if action.source == ids.discard {
            if self.project_settings.writing.is_none() {
                self.discard_settings_draft();
            }
        } else if action.source == ids.refresh {
            if self.project_settings.dirty() {
                self.show_settings_confirmation(ConfirmIntent::Reload);
            } else {
                self.query_settings_again();
            }
        } else if action.source == ids.reload {
            if self.project_settings.dirty() {
                self.show_settings_confirmation(ConfirmIntent::Reload);
            } else {
                self.refresh_settings_from_file();
            }
        } else if action.source == ids.clear {
            if self.settings_fields_editable()
                && let Some(draft) = self.project_settings.draft.as_mut()
            {
                draft.main = None;
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(ids.choice, |w| {
                        w.as_any_mut()
                            .downcast_mut::<Select>()
                            .unwrap()
                            .set_value(Some("none"));
                    });
            }
        } else if action.source == ids.locate {
            self.locate_settings_entry();
        } else {
            return false;
        }
        self.sync_project_settings_form();
        true
    }
    fn discard_settings_draft(&mut self) {
        if let Some(snapshot) = &self.project_settings.snapshot {
            self.project_settings.draft = Some(snapshot.settings.settings.clone());
        }
        self.project_settings.status = "已放弃本页修改".into();
        self.populate_project_settings_fields();
    }
    fn refresh_settings_from_file(&mut self) {
        if self.project_settings.writing.is_some() || self.project_settings.pending.is_some() {
            return;
        }
        // A failed acceptance may have observed a newer manifest or ProjectRevision.
        // Obtain fresh evidence first; never resubmit a known-stale acceptance token.
        // Receiving the new file image remains a separate explicit user action.
        if self.project_settings.stale || self.project_settings.read_failed {
            self.query_settings_again();
            return;
        }
        if let Some(snapshot) = &self.project_settings.snapshot
            && snapshot.settings.external_settings.is_some()
        {
            self.dispatch_settings_write(
                SettingsWrite::Refresh {
                    manifest: snapshot.settings.manifest_hash,
                },
                None,
                None,
            );
        } else {
            self.query_settings_again();
        }
    }
    /// Refresh only the query baseline. It must not accept external file changes.
    fn query_settings_again(&mut self) {
        if let Err(error) = self.begin_project_settings_read() {
            self.project_settings.status = error;
        }
    }
    fn locate_settings_entry(&mut self) {
        let Some(main) = self.project_settings.draft.as_ref().and_then(|d| d.main) else {
            return;
        };
        let Some(snapshot) = self.project_settings.snapshot.as_ref() else {
            return;
        };
        let Some(asset) = snapshot.assets.iter().find(|a| a.asset == main) else {
            return;
        };
        let parent = asset
            .relative_path
            .as_str()
            .rsplit_once('/')
            .map(|(parent, _)| parent);
        let entry = match parent {
            Some(parent) => cell_project::ProjectEntryRef::Folder {
                path: db::AssetPath::new(parent).unwrap(),
            },
            None => cell_project::ProjectEntryRef::Project {
                id: snapshot.lease.project,
            },
        };
        let Some(mut state) =
            self.declarative
                .runtime()
                .scene()
                .with_widget(self.ids.project_browser, |w| {
                    w.as_any()
                        .downcast_ref::<ProjectBrowser>()
                        .unwrap()
                        .snapshot()
                })
        else {
            return;
        };
        state.asset_view_visible = true;
        state.current_location = Some(eui_components::ProjectBrowserLocation {
            source_id: "project".into(),
            entry_key: eui_project::entry_key(&entry),
        });
        let selected = ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: main.to_string(),
        };
        state.selected_entry = Some(selected.clone());
        state.selected_entries = vec![selected];
        state.asset_scroll_offset = [0., 0.];
        self.project_controller.update_browser_projection(&state);
        self.apply_project_outcome(ProjectControllerOutcome {
            model_changed: true,
            status: "已定位项目入口资源".into(),
            ..Default::default()
        });
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.project_browser, |w| {
                let browser = w.as_any_mut().downcast_mut::<ProjectBrowser>().unwrap();
                browser.restore(&state);
                browser.reveal_selected_entry();
            });
        if let Some(host) = self.declarative.output().id("panel-host") {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(host, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui_components::SideBarHost>()
                        .unwrap()
                        .set_active_key("project");
                });
        }
        self.project_settings.locate_pending = Some(main);
        self.with_workbench_mut(|w| {
            w.set_region_visible(eui_components::WorkbenchRegion::Panel, true)
        });
        self.persist_browser_state();
    }
}
