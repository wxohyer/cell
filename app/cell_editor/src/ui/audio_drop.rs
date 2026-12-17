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
                if let Err(error) = self.audio_picker.read_dropped_audio(
                    project,
                    destination,
                    drop.paths(),
                    drop.overflow(),
                ) {
                    self.apply_editor_warning(error);
                }
            }
            Err(outcome) => self.apply_project_outcome(outcome),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn audio_drop_destination(&self, position: Option<Vec2>) -> Option<ProjectBrowserEntryRef> {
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
        if scene.with_widget(self.ids.start_page_layer, |w| w.visibility().is_visible())
            == Some(true)
            || !scene.hit_within(self.ids.project_browser, position)
        {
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
        assert_eq!(app.audio_drop_destination(Some(point)), Some(destination));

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

        let await_drop = |app: &mut CellEditor| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while app.audio_picker.is_pending() || app.project_controller.has_pending_operation() {
                let frame = app.update(&Default::default(), SIZE);
                app.process_frame(frame, SIZE);
                assert!(
                    std::time::Instant::now() < deadline,
                    "audio drop did not settle"
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        let count = |app: &CellEditor| {
            app.project_controller
                .model()
                .items
                .iter()
                .filter(|item| item.kind == ProjectExplorerItemKind::Audio)
                .count()
        };
        drop_files(&mut app, &files, Some(point));
        assert!(app.audio_picker.is_pending());
        await_drop(&mut app);
        assert_eq!(count(&app), 0, "invalid batch partially imported");
        std::fs::write(&files[1], test_wave()).unwrap();

        drop_files(&mut app, &files, Some(point));
        await_drop(&mut app);
        settle(&mut app, None);
        let assert_assets = |app: &CellEditor| {
            let mut items = app
                .project_controller
                .model()
                .items
                .iter()
                .filter(|item| item.kind == ProjectExplorerItemKind::Audio)
                .collect::<Vec<_>>();
            items.sort_by_key(|item| &item.label);
            assert_eq!(items.len(), 2);
            assert!(
                items
                    .iter()
                    .all(|item| item.parent_key.as_deref() == Some(folder_key.as_str()))
            );
            assert!(items[0].label.starts_with("Bell"));
            assert!(items[1].label.starts_with("Wind"));
        };
        assert_assets(&app);
        let saved = app.project_controller.save_project();
        settle(&mut app, Some(saved));
        let closed = app.project_controller.close_project();
        settle(&mut app, Some(closed));
        let reopened = app.project_controller.open_project(selection());
        settle(&mut app, Some(reopened));
        assert_assets(&app);
    }
}
