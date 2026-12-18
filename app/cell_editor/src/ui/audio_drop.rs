//! External audio-drop hit routing and handoff to authorized project import.

use super::*;

impl CellEditor {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn handle_external_audio_drop(&mut self, drop: &input::FileDrop) {
        if !drop
            .paths()
            .iter()
            .any(|path| crate::image_file_picker::is_audio_source(path))
        {
            return;
        }
        let Some(destination) = self.audio_drop_destination(drop.position()) else {
            return;
        };
        match self
            .project_controller
            .audio_import_target(Some(&destination))
        {
            Ok((project, destination)) => {
                let result = self.audio_picker.read_dropped_audio(
                    project,
                    destination,
                    drop.paths(),
                    drop.overflow(),
                    self.project_controller.uses_document_import_limits(),
                );
                self.track_audio_drop_read(result);
            }
            Err(outcome) => self.apply_project_outcome(outcome),
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn handle_web_audio_drop(&mut self, files: web_sys::FileList, position: Vec2) {
        let Some(target) = self.audio_drop_destination(Some(position)) else {
            return;
        };
        match self.project_controller.audio_import_target(Some(&target)) {
            Ok((project, destination)) => {
                let result = self.audio_picker.read_dropped_audio_web(
                    project,
                    destination,
                    files,
                    self.project_controller.uses_document_import_limits(),
                );
                self.track_audio_drop_read(result);
            }
            Err(outcome) => self.apply_project_outcome(outcome),
        }
    }

    fn track_audio_drop_read(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.audio_import_generation =
                    Some(self.project_controller.application_session_generation());
            }
            Err(error) => self.apply_editor_warning(error),
        }
    }

    pub(super) fn audio_drop_destination(
        &self,
        position: Option<Vec2>,
    ) -> Option<ProjectBrowserEntryRef> {
        let position = position?;
        if !self.project_browser_surface_visible()
            || self.project_switch_pending()
            || self.pending_settings_navigation.is_some()
            || self.runtime_modal_blocks_input()
            || self.application_input_owned()
            || self.ui_behavior_test_active()
        {
            return None;
        }
        let scene = self.declarative.runtime().scene();
        if !scene.hit_within(self.ids.project_browser, position) {
            return None;
        }
        scene
            .with_widget(self.ids.project_browser, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()?
                    .file_import_destination_at(position)
                    .filter(|entry| entry.source_id == "project")
            })
            .flatten()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod audio_drop_tests {
    use super::*;
    use eui_components::ProjectExplorerItemKind;

    const SIZE: Vec2 = Vec2::new(1440., 1000.);

    fn test_wave() -> Vec<u8> {
        let mut bytes = b"RIFF".to_vec();
        bytes.extend(1636u32.to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(8000u32.to_le_bytes());
        bytes.extend(16000u32.to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(1600u32.to_le_bytes());
        bytes.resize(1644, 0);
        bytes
    }

    fn drop_files(app: &mut CellEditor, paths: &[std::path::PathBuf], position: Option<Vec2>) {
        let mut input = input::InputManager::new();
        for path in paths {
            input.drop_file(path.clone(), position);
        }
        app.process_input(&input.next_frame(), SIZE);
    }

    fn await_audio_import(app: &mut CellEditor) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.audio_picker.is_pending()
            || app.package_picker.is_pending()
            || app.project_controller.has_pending_operation()
        {
            let frame = app.update(&Default::default(), SIZE);
            app.process_frame(frame, SIZE);
            assert!(
                std::time::Instant::now() < deadline,
                "audio drop did not settle"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    #[test]
    fn audio_menus_share_picker_and_session_guard() {
        use crate::ui::blueprint_tests::{app, settle};

        let temporary = tempfile::tempdir().unwrap();
        let project_file = temporary.path().join("Sound Menus.cell");
        let mut app = app(&temporary);
        let created = app
            .project_controller
            .create_project(ProjectSelection::NativePath(
                project_file.to_str().unwrap().into(),
            ));
        settle(&mut app, Some(created));
        let destination = app
            .project_controller
            .model()
            .items
            .iter()
            .find(|item| item.kind == ProjectExplorerItemKind::ProjectRoot)
            .map(|item| ProjectBrowserEntryRef {
                source_id: "project".into(),
                entry_key: item.key.clone(),
            })
            .unwrap();
        for (source, context_menu) in [
            ("From File.wav", false),
            ("From Context.wav", true),
            ("Stale.wav", false),
        ] {
            let path = temporary.path().join(source);
            std::fs::write(&path, test_wave()).unwrap();
            if context_menu {
                app.package_picker.select_import_files_for_test(vec![path]);
                app.handle_browser_action(ProjectBrowserAction::ImportResources {
                    destination: destination.clone(),
                });
                assert!(app.package_picker.is_pending());
            } else {
                app.audio_picker.select_native_paths_for_test(vec![path]);
                assert!(app.execute_command_id("file.import-audio"));
                assert!(app.audio_picker.is_pending());
            }
            if source == "Stale.wav" {
                app.audio_import_generation = Some(
                    app.project_controller
                        .application_session_generation()
                        .wrapping_sub(1),
                );
            }
            await_audio_import(&mut app);
            settle(&mut app, None);
        }
        let labels = app
            .project_controller
            .model()
            .items
            .iter()
            .filter(|item| item.kind == ProjectExplorerItemKind::Audio)
            .map(|item| item.label.as_str())
            .collect::<Vec<_>>();
        assert_eq!(labels.len(), 2, "{labels:?}");
        assert!(labels.iter().any(|label| label.starts_with("From File")));
        assert!(labels.iter().any(|label| label.starts_with("From Context")));
    }

    #[test]
    fn audio_drop_imports_atomically_into_hit_directory_and_survives_reopen() {
        use crate::ui::blueprint_tests::{app, settle};

        let temporary = tempfile::tempdir().unwrap();
        let project_file = temporary.path().join("Sound Drop.cell");
        let selection = || ProjectSelection::NativePath(project_file.to_str().unwrap().into());
        let mut app = app(&temporary);
        let created = app.project_controller.create_project(selection());
        settle(&mut app, Some(created));

        let root_key = app
            .project_controller
            .model()
            .items
            .iter()
            .find(|item| item.kind == ProjectExplorerItemKind::ProjectRoot)
            .unwrap()
            .key
            .clone();
        app.handle_explorer_action(
            "project",
            ProjectExplorerAction::CreateFolder {
                parent_key: root_key,
            },
        );
        settle(&mut app, None);
        let folder_key = app
            .project_controller
            .model()
            .items
            .iter()
            .find(|item| item.kind == ProjectExplorerItemKind::Folder)
            .expect("created directory")
            .key
            .clone();
        let destination = ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: folder_key.clone(),
        };
        let bounds = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.project_browser, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .unwrap()
                    .entry_bounds(&destination)
            })
            .flatten()
            .expect("visible directory");
        let point = (bounds.min + bounds.max) * 0.5;
        assert_eq!(
            app.audio_drop_destination(Some(point)),
            Some(destination.clone())
        );
        let (_, cell_project::ProjectEntryRef::Folder { path: folder }) = app
            .project_controller
            .audio_import_target(Some(&destination))
            .unwrap()
        else {
            panic!("drop target must be the requested project folder");
        };

        let files = ["Wind.WAV", "Bell.wav"].map(|file| temporary.path().join(file));
        std::fs::write(&files[0], test_wave()).unwrap();
        std::fs::write(&files[1], b"not WAV").unwrap();
        drop_files(&mut app, &files, Some(Vec2::new(5., 3.)));
        assert!(
            !app.audio_picker.is_pending(),
            "drop outside browser was accepted"
        );
        drop_files(&mut app, &files, None);
        assert!(
            !app.audio_picker.is_pending(),
            "positionless drop was accepted"
        );

        let audio = |app: &CellEditor| {
            let catalog = app.project_controller.current_catalog_for_test().unwrap();
            let mut items = catalog
                .assets
                .into_values()
                .filter(|item| item.kind == db::AssetKind::Audio)
                .collect::<Vec<_>>();
            items.sort_by(|left, right| left.display_name.cmp(&right.display_name));
            items
        };
        drop_files(&mut app, &files, Some(point));
        assert!(app.audio_picker.is_pending());
        await_audio_import(&mut app);
        settle(&mut app, None);
        assert!(audio(&app).is_empty(), "invalid batch partially imported");
        std::fs::write(&files[1], test_wave()).unwrap();

        drop_files(&mut app, &files, Some(point));
        assert!(
            app.audio_picker.is_pending(),
            "retry drop did not reach the picker"
        );
        await_audio_import(&mut app);
        settle(&mut app, None);
        let imported = audio(&app);
        let mut status = String::new();
        app.with_workbench_mut(|w| status = w.chrome().status_left.clone());
        assert_eq!(imported.len(), 2, "valid drop failed: {status}");
        assert_eq!(
            imported[0].path.as_str(),
            format!("{}/Bell.wav", folder.as_str())
        );
        assert_eq!(
            imported[1].path.as_str(),
            format!("{}/Wind.WAV", folder.as_str())
        );
        let saved = app.project_controller.save_project();
        settle(&mut app, Some(saved));
        let closed = app.project_controller.close_project();
        settle(&mut app, Some(closed));
        let reopened = app.project_controller.open_project(selection());
        settle(&mut app, Some(reopened));
        assert_eq!(
            audio(&app),
            imported,
            "saved audio did not reopen unchanged"
        );
    }
}
