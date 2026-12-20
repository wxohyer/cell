//! Frozen menu targets share the normal OpenProject and settings confirmation path.
use super::*;
use cell_project::ProjectLocator;

impl CellEditor {
    fn recent_items(&self) -> Vec<(String, String)> {
        let generation = self.project_controller.recent_projects_generation();
        self.project_controller
            .recent_projects()
            .iter()
            .enumerate()
            .map(|(index, record)| {
                let location = match &record.locator {
                    ProjectLocator::DesktopPath(path) => path.display().to_string(),
                    ProjectLocator::BrowserProject(project) => project.to_string(),
                    ProjectLocator::RemoteProject(project) => project.clone(),
                };
                (
                    format!("file.recent.{generation}.{index}"),
                    format!("{} — {location}", record.name),
                )
            })
            .collect()
    }
    pub(super) fn recent_native_items(&self) -> Vec<NativeMenuItem> {
        let items = self.recent_items();
        if items.is_empty() {
            return vec![
                NativeMenuItem::new("file.recent.empty", "暂无最近项目").with_enabled(false),
            ];
        }
        let enabled = self.command_enabled(CellEditorCommand::OpenProject, &self.command_context());
        items
            .into_iter()
            .map(|(id, title)| NativeMenuItem::new(id, title).with_enabled(enabled))
            .collect()
    }
    fn trash_target(&self) -> Option<(String, cell_project::ProjectEntryRef)> {
        if self.application_input_owned()
            || self.ui_behavior_test_active()
            || self.project_switch_pending()
        {
            return None;
        }
        let context = self.command_context();
        let (project, dir, revision) = self
            .project_controller
            .resolve_resource_import_target(context.destination.as_ref())
            .ok()?;
        let generation = self.project_controller.application_session_generation();
        Some((format!("{project}.{generation}.{}", revision.value()), dir))
    }

    pub(super) fn trash_native_items(&self) -> Vec<NativeMenuItem> {
        let batches = self.project_controller.resource_trash();
        if batches.is_empty() {
            return vec![NativeMenuItem::new("trash.empty", "回收站为空").with_enabled(false)];
        }
        let target = self.trash_target();
        batches
            .into_iter()
            .map(|item| {
                let suffix = format!(
                    "{}.{}",
                    target.as_ref().map_or("", |t| t.0.as_str()),
                    item.id
                );
                let here = target
                    .as_ref()
                    .map(|(_, dir)| eui_project::entry_key(dir))
                    .unwrap_or_default();
                let purge = if self.pending_trash_purge.as_deref() == Some(&suffix) {
                    NativeMenuItem::new(
                        format!("trash.confirm.{suffix}"),
                        "确认永久删除并清除资源撤销记录，不可撤销",
                    )
                } else {
                    NativeMenuItem::new(format!("trash.purge.{suffix}"), "永久删除…")
                };
                NativeMenuItem::submenu(
                    format!("{}（{} 项）", item.label, item.asset_count),
                    [
                        NativeMenuItem::new(format!("trash.restore.{suffix}"), "恢复到原位置"),
                        NativeMenuItem::new(
                            format!("trash.here.{suffix}.{here}"),
                            "恢复到当前目录",
                        ),
                        purge,
                    ],
                )
                .with_enabled(target.is_some())
            })
            .collect()
    }

    pub(super) fn execute_trash_command(&mut self, id: &str) -> bool {
        let Some((stamp, dir)) = self.trash_target() else {
            return false;
        };
        for item in self.project_controller.resource_trash() {
            let suffix = format!("{stamp}.{}", item.id);
            let batch = item.id;
            let (cmd, label) = if id == format!("trash.restore.{suffix}") {
                (
                    cell_project::ProjectCommand::RestoreResourceBatch {
                        batch,
                        destination: None,
                    },
                    "恢复资源",
                )
            } else if id == format!("trash.here.{suffix}.{}", eui_project::entry_key(&dir)) {
                (
                    cell_project::ProjectCommand::RestoreResourceBatch {
                        batch,
                        destination: Some(dir.clone()),
                    },
                    "恢复资源",
                )
            } else if id == format!("trash.purge.{suffix}") {
                self.pending_trash_purge = Some(suffix);
                self.with_workbench_mut(|w| {
                    w.chrome_mut().status_left =
                        "请在项目回收站再次确认永久删除；这会清除资源撤销记录".into()
                });
                self.sync_recent_project_menu();
                return true;
            } else if id == format!("trash.confirm.{suffix}")
                && self.pending_trash_purge.as_deref() == Some(&suffix)
            {
                (
                    cell_project::ProjectCommand::PurgeResourceBatch { batch },
                    "永久删除资源",
                )
            } else {
                continue;
            };
            self.pending_trash_purge = None;
            let outcome = self
                .project_controller
                .execute_resource_action(cmd, format!("{label}「{}」", item.label));
            self.apply_project_outcome(outcome);
            return true;
        }
        false
    }

    pub(super) fn sync_recent_project_menu(&mut self) {
        let items = self.recent_native_items();
        let trash = self.trash_native_items();
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.title_menu, |widget| {
                let Some(menu) = widget.as_any_mut().downcast_mut::<eui::Menu>() else {
                    return;
                };
                let mut entries = menu.entries().to_vec();
                fn children(items: &[NativeMenuItem], prefix: &str) -> Vec<eui::MenuEntry> {
                    items
                        .iter()
                        .enumerate()
                        .map(|(i, item)| {
                            if let Some(nested) = &item.children {
                                let key = format!("{prefix}.{i}");
                                let mut submenu = eui::NavigationSubMenu::new(&key, &item.title)
                                    .with_children(children(nested, &key));
                                submenu.enabled = item.enabled;
                                eui::MenuEntry::SubMenu(submenu)
                            } else {
                                let mut entry =
                                    eui::NavigationMenuItem::new(&item.command, &item.title);
                                entry.enabled = item.enabled;
                                eui::MenuEntry::Item(entry)
                            }
                        })
                        .collect()
                }
                fn update(entries: &mut [eui::MenuEntry], key: &str, items: &[NativeMenuItem]) {
                    for entry in entries {
                        if let eui::MenuEntry::SubMenu(submenu) = entry {
                            if submenu.key == key {
                                submenu.children = children(items, key);
                            } else {
                                update(&mut submenu.children, key, items);
                            }
                        }
                    }
                }
                update(&mut entries, "file.open-recent", &items);
                update(&mut entries, "file.trash", &trash);
                if entries != menu.entries() {
                    menu.clear();
                    for entry in entries {
                        menu.push(entry).expect("unique recent menu keys");
                    }
                }
            });
    }
    pub(super) fn open_recent_project(&mut self, id: &str) -> bool {
        let Some((generation, index)) = id
            .strip_prefix("file.recent.")
            .and_then(|v| v.split_once('.'))
            .and_then(|(g, i)| Some((g.parse::<u64>().ok()?, i.parse::<usize>().ok()?)))
        else {
            return false;
        };
        if generation != self.project_controller.recent_projects_generation() {
            return false;
        }
        let Some(record) = self.project_controller.recent_projects().get(index) else {
            return false;
        };
        if self.project_controller.current_project_id() == Some(record.project_id) {
            self.with_workbench_mut(|w| w.chrome_mut().status_left = "该项目已打开".into());
            return true;
        }
        let selection = match &record.locator {
            ProjectLocator::DesktopPath(path) => {
                let Some(path) = path.to_str() else {
                    self.with_workbench_mut(|w| {
                        w.chrome_mut().status_left =
                            "项目路径无法表示为有效文本，请使用打开项目选择器".into()
                    });
                    return true;
                };
                ProjectSelection::NativePath(path.into())
            }
            ProjectLocator::BrowserProject(project) => ProjectSelection::WebProject(*project),
            ProjectLocator::RemoteProject(_) => return false,
        };
        self.open_selected_project(selection)
    }

    pub(super) fn open_selected_project(&mut self, selection: ProjectSelection) -> bool {
        self.pending_settings_navigation = None;
        self.pending_recent_project = Some((
            self.project_controller.application_session_generation(),
            selection,
        ));
        self.execute_navigation_continuation(CellEditorCommand::OpenProject.id())
    }
    pub(super) fn resume_settings_navigation(&mut self) -> bool {
        let Some((command, generation)) = self.pending_settings_navigation else {
            return false;
        };
        if generation != self.project_controller.application_session_generation() {
            self.pending_settings_navigation = None;
            self.pending_recent_project = None;
            return false;
        }
        // Closing Settings restores the previous document through asynchronous author reads.
        // Retain the frozen target until this temporary work has completed.
        if self.project_controller.has_pending_operation()
            || self.project_controller.has_pending_author_operation()
            || self.current_live_gate() == crate::application_run_control::AuthorStartGate::Pending
        {
            return false;
        }
        self.pending_settings_navigation = None;
        self.execute_navigation_continuation(command.id())
    }

    pub(super) fn project_navigation_ready(&mut self) -> bool {
        let run_active = self.application_run_ui.preparing.is_some()
            || self
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .is_some_and(|live| {
                    !matches!(
                        live.run.observe().state,
                        cell_runtime::RunState::Stopped
                            | cell_runtime::RunState::Faulted
                            | cell_runtime::RunState::Completed
                    )
                });
        let message = if run_active {
            Some("请先停止运行，再切换项目")
        } else if self.current_live_gate() != crate::application_run_control::AuthorStartGate::Ready
        {
            Some("请先确认或取消当前编辑，再切换项目")
        } else {
            None
        };
        if let Some(message) = message {
            self.with_workbench_mut(|w| w.chrome_mut().status_left = message.into());
            false
        } else {
            true
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::project_picker::{FixedProjectPicker, ProjectSelectionResult};
    use cell_project::{DesktopProjectStoreProvider, ProjectCreateRequest, ProjectStoreProvider};
    use eui_winit::PlatformKind;
    fn pump(app: &mut CellEditor) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while app.project_controller.needs_background_poll() {
            if let Some(outcome) = app.project_controller.poll_async() {
                app.apply_project_outcome(outcome);
            }
            assert!(std::time::Instant::now() < deadline, "recent task timeout");
            std::thread::yield_now();
        }
        app.sync_command_states();
    }
    fn fixture() -> (
        tempfile::TempDir,
        CellEditor,
        Vec<cell_project::ProjectStoreRecord>,
    ) {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let provider = DesktopProjectStoreProvider::with_user_state_root(&state);
        let records: Vec<_> = (0..2)
            .map(|i| {
                let path = temp.path().join(format!("项目 {i}.cell"));
                let session = pollster::block_on(
                    crate::project_controller::document_project::create_v3_session(
                        &provider,
                        ProjectCreateRequest {
                            name: "同名课件".into(),
                            locator: Some(ProjectLocator::DesktopPath(path.clone())),
                        },
                    ),
                )
                .unwrap();
                let record = cell_project::ProjectStoreRecord {
                    project_id: session.manifest().project_id,
                    name: session.manifest().name.clone(),
                    locator: ProjectLocator::DesktopPath(path.canonicalize().unwrap()),
                };
                drop(session);
                pollster::block_on(provider.remember_recent_project(record.clone())).unwrap();
                record
            })
            .collect();
        let picker = FixedProjectPicker::new([ProjectSelectionResult::Cancelled]);
        let mut app = CellEditor::new_with_platform_and_picker(
            PlatformCapabilities::for_platform(PlatformKind::Windows),
            Box::new(picker),
        );
        app.project_controller.set_user_state_root_for_test(state);
        pump(&mut app);
        (temp, app, records)
    }
    #[test]
    fn open_recent_menu_freezes_target_reopens_and_retires_old_generation() {
        let (temp, mut app, records) = fixture();
        assert_eq!(app.recent_items().len(), 2);
        let stale = app.recent_items()[1].0.clone();
        assert!(app.execute_command_id(&stale));
        pump(&mut app);
        assert_eq!(
            app.project_controller.current_project_id(),
            Some(records[0].project_id)
        );
        assert_eq!(app.project_controller.recent_projects()[0], records[0]);
        assert!(!app.execute_command_id(&stale));
        let second = app.recent_items()[1].0.clone();
        assert!(app.execute_command_id(&second));
        pump(&mut app);
        assert_eq!(
            app.project_controller.current_project_id(),
            Some(records[1].project_id)
        );
        let current = app.recent_items()[0].0.clone();
        let generation = app.project_controller.application_session_generation();
        assert!(app.execute_command_id(&current));
        assert_eq!(
            app.project_controller.application_session_generation(),
            generation
        );
        let missing = if let ProjectLocator::DesktopPath(path) = &records[0].locator {
            path
        } else {
            unreachable!()
        };
        std::fs::rename(missing, temp.path().join("Moved.cell")).unwrap();
        assert!(app.execute_command_id(&app.recent_items()[1].0.clone()));
        pump(&mut app);
        assert_eq!(
            app.project_controller.current_project_id(),
            Some(records[1].project_id)
        );
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        assert_eq!(
            pollster::block_on(provider.list_recent_projects()).unwrap()[0],
            records[1]
        );
    }
    #[test]
    fn recent_menu_projects_render_on_native_and_eui_and_ordinary_open_clears_old_continuation() {
        let (_temp, mut app, records) = fixture();
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.title_menu, |w| {
                let menu = w.as_any().downcast_ref::<eui::Menu>().unwrap();
                assert!(
                    menu.item_label(&app.recent_items()[0].0)
                        .unwrap()
                        .contains("项目 1.cell")
                );
            })
            .unwrap();
        app.platform = PlatformCapabilities::for_platform(PlatformKind::MacOs);
        let groups = app.native_menu_groups();
        let recent = groups
            .iter()
            .flat_map(|g| &g.items)
            .find(|i| i.title == "Open Recent")
            .unwrap();
        assert_eq!(recent.children.as_ref().unwrap().len(), 2);
        app.pending_recent_project = Some((
            app.project_controller.application_session_generation(),
            ProjectSelection::NativePath(match &records[0].locator {
                ProjectLocator::DesktopPath(path) => path.to_str().unwrap().into(),
                _ => unreachable!(),
            }),
        ));
        assert!(app.execute_command_id("file.open-project"));
        assert!(app.pending_recent_project.is_none());
        assert!(app.project_controller.current_project_id().is_none());
    }
}
