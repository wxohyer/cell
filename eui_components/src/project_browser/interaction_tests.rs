use super::*;
use crate::ProjectExplorerCapabilities;
use eui::{PointerState, UiFrame, UiInput, UiRuntime, UiScene};

fn entry(key: &str) -> ProjectBrowserEntryRef {
    ProjectBrowserEntryRef {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: key.into(),
    }
}

fn model() -> ProjectExplorerModel {
    let item = |key: String, parent: Option<&str>, label: String, kind| ProjectExplorerItem {
        key,
        parent_key: parent.map(str::to_owned),
        label,
        secondary: None,
        tooltip: None,
        kind,
        state: ProjectExplorerItemState::Clean,
        capabilities: ProjectExplorerCapabilities {
            rename: true,
            ..Default::default()
        },
    };
    let mut items = vec![
        item(
            "root".into(),
            None,
            "Demo".into(),
            ProjectExplorerItemKind::ProjectRoot,
        ),
        item(
            "folder".into(),
            Some("root"),
            "A folder".into(),
            ProjectExplorerItemKind::Folder,
        ),
        item(
            "asset".into(),
            Some("root"),
            "Robot.glb".into(),
            ProjectExplorerItemKind::Model,
        ),
    ];
    for index in 0..50 {
        items.push(item(
            format!("entry-{index:03}"),
            Some("root"),
            format!("Folder {index:03} with a name that exceeds the narrow pane width"),
            ProjectExplorerItemKind::Folder,
        ));
    }
    ProjectExplorerModel {
        generation: 1,
        state: ProjectExplorerState::Ready,
        title: "PROJECT".into(),
        items,
        ..Default::default()
    }
}

struct Harness {
    runtime: UiRuntime,
    id: WidgetId,
    size: Vec2,
}

#[test]
fn physical_secondary_click_reveal_uses_clicked_entry_in_tiles_and_list() {
    for mode in [ProjectBrowserViewMode::Tiles, ProjectBrowserViewMode::List] {
        let mut h = Harness::new(mode);
        h.edit(|browser| {
            let mut compact = model();
            compact.items.retain(|item| !item.key.starts_with("entry-"));
            browser.set_model(compact).unwrap();
            browser.set_file_manager_host("project", Some("Show in Finder"), 12);
            browser.model.state.selected_entry = Some(entry("folder"));
            browser.model.state.selected_entries = vec![entry("folder")];
            browser.asset_view_mut().set_selected_key(Some("folder"));
        });
        h.tick();
        let bounds = h.browser(|browser| browser.entry_bounds(&entry("asset")).unwrap());
        let frame = h.runtime.scene_mut().update(
            h.size,
            UiInput {
                secondary_pointer_pressed: true,
                pointer: Some(PointerState {
                    position: (bounds.min + bounds.max) * 0.5,
                    pressed: false,
                    released: false,
                }),
                ..Default::default()
            },
        );
        h.mapped(&frame);
        h.edit(|browser| {
            assert!(browser.context.menu.is_visible());
            let action = UiAction::new(browser.context.menu.id(), UiActionKind::SelectionChanged).with_value(UiActionValue::Selection {index:0,key:Some(UiSelectionKey::StableId(browser.context.reveal))});
            assert!(matches!(browser.actions_from_ui(&action).as_slice(), [ProjectBrowserAction::RevealInFileManager {target, host_generation:12,..}] if target==&entry("asset")));
        });
    }
}

#[test]
fn secondary_click_preserves_package_export_multiselection_in_tiles_and_list() {
    for mode in [ProjectBrowserViewMode::Tiles, ProjectBrowserViewMode::List] {
        let mut h = Harness::new(mode);
        h.edit(|browser| {
            let mut compact = model();
            compact.items.retain(|item| !item.key.starts_with("entry-"));
            browser.set_model(compact).unwrap();
        });
        h.tick();
        let entries = vec![entry("folder"), entry("asset")];
        h.edit(|browser| {
            browser.model.state.selected_entry = Some(entry("asset"));
            browser.model.state.selected_entries = entries.clone();
            browser
                .asset_view_mut()
                .set_selected_keys(vec!["folder".into(), "asset".into()], Some("asset"));
        });
        let bounds = h.browser(|browser| browser.entry_bounds(&entry("asset")).unwrap());
        let frame = h.runtime.scene_mut().update(
            h.size,
            UiInput {
                secondary_pointer_pressed: true,
                pointer: Some(PointerState {
                    position: (bounds.min + bounds.max) * 0.5,
                    pressed: false,
                    released: false,
                }),
                ..Default::default()
            },
        );
        h.mapped(&frame);
        h.edit(|browser| {
            assert_eq!(browser.model.state.selected_entries.len(), 2);
            assert!(browser.context.menu.is_visible());
            let export = UiAction::new(browser.context.menu.id(), UiActionKind::SelectionChanged)
                .with_value(UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::StableId(browser.context.export_package)),
                });
            let actions = browser.actions_from_ui(&export);
            let [ProjectBrowserAction::ExportPackage { entries: actual }] = actions.as_slice()
            else {
                panic!("expected a package export action, got {actions:?}");
            };
            assert_eq!(
                actual.iter().collect::<BTreeSet<_>>(),
                entries.iter().collect::<BTreeSet<_>>()
            );
        });
    }
}

impl Harness {
    fn new(mode: ProjectBrowserViewMode) -> Self {
        let mut browser = ProjectBrowser::new();
        browser.set_model(model()).unwrap();
        browser.set_view_mode(mode);
        let id = browser.id();
        let frame = eui::Frame::none().with_inner_margin(eui::Margin::new(20., 40., 30., 30.));
        let mut h = Self {
            runtime: UiRuntime::new(UiScene::new(eui::FrameContainer::new(
                frame,
                Box::new(browser),
            ))),
            id,
            size: Vec2::new(900., 420.),
        };
        h.tick();
        h
    }
    fn browser<R>(&self, f: impl FnOnce(&ProjectBrowser) -> R) -> R {
        self.runtime
            .scene()
            .with_widget(self.id, |widget| f(widget.as_any().downcast_ref().unwrap()))
            .unwrap()
    }
    fn edit<R>(&mut self, f: impl FnOnce(&mut ProjectBrowser) -> R) -> R {
        self.runtime
            .scene_mut()
            .with_widget_mut(self.id, |widget| {
                f(widget.as_any_mut().downcast_mut().unwrap())
            })
            .unwrap()
    }
    fn mapped(&mut self, frame: &UiFrame) -> Vec<ProjectBrowserAction> {
        self.edit(|browser| {
            frame
                .actions
                .iter()
                .flat_map(|action| browser.actions_from_ui(action))
                .collect()
        })
    }
    fn tick(&mut self) -> Vec<ProjectBrowserAction> {
        let frame = self.runtime.update(self.size);
        self.mapped(&frame)
    }
    fn context_rename(&mut self, pane: BrowserPane, key: &str) {
        self.edit(|browser| {
            let (source, key) = match pane {
                BrowserPane::SourceTree => (
                    browser.source_tree_id(),
                    tree_ui_key(DEFAULT_SOURCE_ID, key),
                ),
                BrowserPane::Assets => (browser.asset_view_id(), key.into()),
            };
            let context = UiAction::new(source, UiActionKind::ContextRequested).with_value(
                UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text(key)),
                },
            );
            browser.actions_from_ui(&context);
            let rename = UiAction::new(browser.context.menu.id(), UiActionKind::SelectionChanged)
                .with_value(UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::StableId(browser.context.rename)),
                });
            assert!(
                browser
                    .actions_from_ui(&rename)
                    .iter()
                    .any(|action| matches!(
                        action,
                        ProjectBrowserAction::Explorer {
                            action: ProjectExplorerAction::BeginRename { .. },
                            ..
                        }
                    ))
            );
        });
        self.tick();
        self.runtime
            .focus_widget(self.browser(|b| b.rename_input_id()));
        self.tick();
    }
    fn splitter(&self) -> Vec2 {
        self.browser(|b| { let r = b.panes.splitter.separator_bounds(0).unwrap(); (r.min + r.max) * 0.5 })
    }
    fn press_and_move(&mut self, from: Vec2, to: Vec2) {
        self.runtime.pointer_moved(from);
        self.runtime.pointer_pressed();
        self.runtime.pointer_moved(to);
        self.tick();
    }
    fn release(&mut self, position: Vec2) -> Vec<ProjectBrowserAction> {
        self.runtime.pointer_moved(position);
        self.runtime.pointer_released();
        self.tick()
    }
}

#[test]
fn scrolled_asset_selection_keeps_a_visible_pointer_target_in_place() {
    for mode in [ProjectBrowserViewMode::List, ProjectBrowserViewMode::Tiles] {
        let mut h = Harness::new(mode);
        h.edit(|browser| {
            let bounds = browser.asset_view().item_bounds(20).unwrap();
            let viewport = browser.panes.asset_scroll().viewport_rect();
            browser.panes.asset_scroll_mut().set_scroll_offset(Vec2::new(
                0.0,
                bounds.min.y - viewport.min.y - bounds.height(),
            ));
        });
        h.tick();
        let (point, key, offset) = h.browser(|browser| {
            let bounds = browser.asset_view().item_bounds(20).unwrap();
            let viewport = browser.panes.asset_scroll().viewport_rect();
            let offset = browser.panes.asset_scroll().scroll_offset();
            let point = (bounds.min + bounds.max) * 0.5 - offset;
            assert!(offset.y > 0.0);
            assert!(point.x >= viewport.min.x && point.x <= viewport.max.x);
            assert!(bounds.min.y - offset.y >= viewport.min.y);
            assert!(bounds.max.y - offset.y <= viewport.max.y);
            (point, browser.asset_view().items[20].key.clone(), offset)
        });
        h.runtime.pointer_moved(point);
        h.runtime.pointer_pressed();
        h.tick();
        let actions = h.release(point);
        assert!(actions.iter().any(|action| matches!(
            action,
            ProjectBrowserAction::Explorer {
                action: ProjectExplorerAction::Select { key: selected }, ..
            } if selected == &key
        )));
        h.tick();
        h.browser(|browser| {
            assert_eq!(browser.selected_entry(), Some(&entry(&key)));
            assert_eq!(browser.panes.asset_scroll().scroll_offset(), offset, "{mode:?}");
        });
    }
}

#[test]
fn scrolled_asset_selection_reveals_keyboard_targets_in_both_directions() {
    for mode in [ProjectBrowserViewMode::List, ProjectBrowserViewMode::Tiles] {
        let mut h = Harness::new(mode);
        let view_id = h.browser(ProjectBrowser::asset_view_id);
        h.runtime.focus_widget(view_id);
        h.tick();
        for to_end in [true, false] {
            let index = h.browser(|browser| {
                let index = if to_end {
                    browser.asset_view().items.len() - 1
                } else {
                    0
                };
                let bounds = browser.asset_view().item_bounds(index).unwrap();
                let viewport = browser.panes.asset_scroll().viewport_rect();
                let offset = browser.panes.asset_scroll().scroll_offset();
                assert!(
                    bounds.max.y - offset.y < viewport.min.y
                        || bounds.min.y - offset.y > viewport.max.y
                );
                index
            });
            if to_end {
                h.runtime.move_to_end();
            } else {
                h.runtime.move_to_start();
            }
            let actions = h.tick();
            h.tick();
            h.browser(|browser| {
                let key = &browser.asset_view().items[index].key;
                assert!(actions.iter().any(|action| matches!(
                    action,
                    ProjectBrowserAction::Explorer {
                        action: ProjectExplorerAction::Select { key: selected }, ..
                    } if selected == key
                )));
                let bounds = browser.asset_view().item_bounds(index).unwrap();
                let viewport = browser.panes.asset_scroll().viewport_rect();
                let offset = browser.panes.asset_scroll().scroll_offset();
                assert!(bounds.min.y - offset.y >= viewport.min.y - 0.01, "{mode:?}");
                assert!(bounds.max.y - offset.y <= viewport.max.y + 0.01, "{mode:?}");
            });
        }
    }
}

#[test]
fn inline_rename_uses_the_originating_name_slot_without_reflow() {
    for (pane, mode) in [
        (BrowserPane::SourceTree, ProjectBrowserViewMode::Tiles),
        (BrowserPane::Assets, ProjectBrowserViewMode::Tiles),
        (BrowserPane::Assets, ProjectBrowserViewMode::List),
    ] {
        let mut h = Harness::new(mode);
        let before = h.browser(|b| (b.geometry.source_bounds, b.geometry.asset_bounds, b.geometry.toolbar_bounds));
        h.context_rename(pane, "folder");
        h.browser(|b| {
            assert_eq!(b.rename.pane, pane);
            assert_eq!((b.geometry.source_bounds, b.geometry.asset_bounds, b.geometry.toolbar_bounds), before);
            assert_eq!(
                b.rename.input.bounds(),
                b.inline_rename_geometry().unwrap().0
            );
            assert_eq!(b.rename.input.text(), "A folder");
            assert_eq!(b.rename.input.selection_range(), Some(0.."A folder".len()));
            let panel = if pane == BrowserPane::SourceTree {
                b.geometry.source_bounds
            } else {
                b.geometry.asset_bounds
            };
            assert!(b.rename.input.bounds().min.x >= panel.min.x);
            assert!(b.rename.input.bounds().max.x <= panel.max.x);
            assert!(b.rename.input.bounds().min.y >= panel.min.y);
            assert!(b.rename.input.bounds().height() < 30.0);
        });
    }
}

#[test]
fn inline_text_entry_submits_once_and_escape_discards_the_draft() {
    let mut h = Harness::new(ProjectBrowserViewMode::List);
    h.context_rename(BrowserPane::Assets, "folder");
    h.runtime.insert_text("Renamed folder");
    assert!(h.tick().iter().all(|action| !matches!(
        action,
        ProjectBrowserAction::Explorer {
            action: ProjectExplorerAction::CommitRename { .. },
            ..
        }
    )));
    h.edit(|b| {
        assert_eq!(b.rename.input.text(), "Renamed folder");
        assert!(b.begin_rename(entry("folder")));
        assert_eq!(b.rename.input.text(), "Renamed folder");
        assert_eq!(
            b.model.sources[DEFAULT_SOURCE_ID].items["folder"].label,
            "A folder"
        );
    });
    h.runtime.submit_text();
    let actions = h.tick();
    let commits = actions.iter().filter(|action| matches!(action,
        ProjectBrowserAction::Explorer { action: ProjectExplorerAction::CommitRename { key, name }, .. }
            if key == "folder" && name == "Renamed folder")).count();
    assert_eq!(commits, 1);
    h.edit(ProjectBrowser::finish_rename);
    h.tick();
    h.context_rename(BrowserPane::Assets, "folder");
    h.runtime.insert_text("Discard this");
    h.tick();
    let frame = h.runtime.scene_mut().update(
        h.size,
        UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    assert!(h.mapped(&frame).iter().all(|action| !matches!(
        action,
        ProjectBrowserAction::Explorer {
            action: ProjectExplorerAction::CommitRename { .. },
            ..
        }
    )));
    h.browser(|b| {
        assert!(b.rename.target.is_none());
        assert!(b.asset_view().editing_key.is_none());
        assert_eq!(
            b.model.sources[DEFAULT_SOURCE_ID].items["folder"].label,
            "A folder"
        );
    });
}

#[test]
fn inline_editor_follows_scroll_and_cancels_when_the_name_leaves_the_viewport() {
    let mut h = Harness::new(ProjectBrowserViewMode::List);
    h.edit(|b| {
        let index = b
            .asset_view()
            .items
            .iter()
            .position(|item| item.key == "entry-020")
            .unwrap();
        let y = b.asset_view().item_bounds(index).unwrap().min.y;
        let offset = y - b.panes.asset_scroll().viewport_rect().min.y - 40.0;
        b.panes.asset_scroll_mut().set_scroll_offset(Vec2::new(0.0, offset));
    });
    h.tick();
    h.context_rename(BrowserPane::Assets, "entry-020");
    let before = h.browser(|b| b.rename.input.bounds());
    h.edit(|b| {
        let offset = b.panes.asset_scroll().scroll_offset();
        b.panes.asset_scroll_mut().set_scroll_offset(offset + Vec2::new(0.0, 8.0));
        assert!(
            b.invalidation().needs_layout(),
            "inline rename must explicitly follow a paint-only scroll"
        );
    });
    h.tick();
    h.browser(|b| {
        assert!(b.rename.target.is_some());
        assert!((b.rename.input.bounds().min.y - (before.min.y - 8.0)).abs() < 0.01);
    });
    h.edit(|b| b.panes.asset_scroll_mut().set_scroll_offset(Vec2::new(0.0, 10000.0)));
    h.tick();
    assert!(h.browser(|b| b.rename.target.is_none()));
}

#[test]
fn splitter_captures_outside_the_browser_and_clamps_both_panes() {
    let mut h = Harness::new(ProjectBrowserViewMode::Tiles);
    let start = h.splitter();
    h.runtime.pointer_moved(start);
    let frame = h.runtime.update(h.size);
    assert!(format!("{:?}", frame.cursor_icon).contains("EwResize"));
    h.press_and_move(start, start - Vec2::new(1000.0, 0.0));
    h.browser(|b| {
        assert!(b.panes.splitter.is_dragging());
        assert_eq!(b.geometry.source_bounds.width(), layout::SOURCE_MIN_WIDTH);
        assert!(b.drag_state.drag.entries.is_empty());
    });
    let actions = h.release(start + Vec2::new(2000.0, 0.0));
    assert!(actions.contains(&ProjectBrowserAction::StateChanged));
    assert!(
        actions
            .iter()
            .all(|a| !matches!(a, ProjectBrowserAction::Explorer { .. }))
    );
    h.browser(|b| {
        assert!(!b.panes.splitter.is_dragging());
        assert_eq!(b.geometry.asset_bounds.width(), layout::ASSET_MIN_WIDTH);
        assert_eq!(b.geometry.source_bounds.width(), b.source_width_limits().1);
    });
}

#[test]
fn splitter_uses_the_last_position_even_when_moves_reverse_in_one_frame() {
    let mut h = Harness::new(ProjectBrowserViewMode::List);
    let start = h.splitter();
    let width = h.browser(|b| b.geometry.source_bounds.width());
    h.runtime.pointer_moved(start);
    h.runtime.pointer_pressed();
    h.runtime.pointer_moved(start + Vec2::new(100.0, 0.0));
    h.runtime.pointer_moved(start);
    h.runtime.pointer_released();
    h.tick();
    assert_eq!(h.browser(|b| b.geometry.source_bounds.width()), width);
}

#[test]
fn splitter_escape_restores_width_and_secondary_click_does_not_start_a_drag() {
    let mut h = Harness::new(ProjectBrowserViewMode::Tiles);
    h.runtime.focus_widget(h.browser(|b| b.asset_view_id()));
    h.tick();
    let original = h.browser(|b| (b.geometry.source_bounds.width(), b.model.state.source_width));
    let start = h.splitter();
    let end = start + Vec2::new(80.0, 0.0);
    h.press_and_move(start, end);
    let frame = h.runtime.scene_mut().update(
        h.size,
        UiInput {
            cancel: true,
            pointer: Some(PointerState {
                position: end,
                pressed: true,
                released: false,
            }),
            ..Default::default()
        },
    );
    assert!(h.mapped(&frame).is_empty());
    h.browser(|b| {
        assert!(!b.panes.splitter.is_dragging());
        assert_eq!((b.geometry.source_bounds.width(), b.model.state.source_width), original);
    });
    h.release(start);
    h.runtime.scene_mut().update(
        h.size,
        UiInput {
            secondary_pointer_pressed: true,
            pointer: Some(PointerState {
                position: start,
                pressed: false,
                released: false,
            }),
            ..Default::default()
        },
    );
    h.browser(|b| {
        assert!(!b.panes.splitter.is_dragging());
        assert_eq!(b.model.state.source_width, original.1);
    });
}

#[test]
fn current_browser_preferences_round_trip_default_optional_fields_and_reject_invalid_width() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    let state = ProjectBrowserState {
        source_width: Some(315.0),
        ..browser.snapshot()
    };
    let json = serde_json::to_string(&state).unwrap();
    browser.restore(&serde_json::from_str(&json).unwrap());
    browser.layout(Vec2::new(20.0, 30.0), Vec2::new(840.0, 360.0));
    assert_eq!(browser.geometry.source_bounds.width(), 315.0);
    let mut omitted = serde_json::to_value(&state).unwrap();
    omitted.as_object_mut().unwrap().remove("source_width");
    omitted.as_object_mut().unwrap().remove("selected_entries");
    let omitted: ProjectBrowserState = serde_json::from_value(omitted).unwrap();
    assert_eq!(omitted.source_width, None);
    assert!(omitted.selected_entries.is_empty());
    browser.restore(&omitted);
    browser.layout(Vec2::ZERO, Vec2::new(840.0, 360.0));
    assert_eq!(browser.geometry.source_bounds.width(), browser.style.style.source_width);
    browser.restore(&ProjectBrowserState {
        source_width: Some(f32::NAN),
        ..omitted
    });
    assert_eq!(browser.snapshot().source_width, None);
    browser.layout(Vec2::ZERO, Vec2::new(4.0, 10.0));
    assert!(browser.geometry.source_bounds.width() >= 0.0 && browser.geometry.source_bounds.height() >= 0.0);
    assert!(browser.geometry.asset_bounds.width() >= 0.0 && browser.geometry.asset_bounds.height() >= 0.0);
    assert!(browser.geometry.asset_bounds.max.x <= browser.geometry.bounds.max.x);
}

#[test]
fn long_names_keep_full_identity_but_fit_the_visible_name_slot() {
    let h = Harness::new(ProjectBrowserViewMode::List);
    h.browser(|b| {
        assert!(b.source_tree().bounds().width() <= b.panes.source_tree_scroll().viewport_rect().width());
        let key = tree_ui_key(DEFAULT_SOURCE_ID, "entry-000");
        let label = b.source_tree().label_bounds_for_key(&key).unwrap();
        assert!(label.max.x <= b.panes.source_tree_scroll().viewport_rect().max.x);
        assert!(b.model.sources[DEFAULT_SOURCE_ID].items["entry-000"].label.len() > 40);
    });
    let mut font = eui::FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    for text in [
        "A very long asset label with spaces.glb",
        "很长的资源名称用于测试省略显示和完整编辑.glb",
    ] {
        let label = asset_view::fit_asset_label(&mut renderer, text, 11.0, 80.0);
        assert!(label.ends_with("..."));
        assert!(
            renderer
                .layout_text(&label, 11.0, Vec2::ZERO, None)
                .bounds
                .width()
                <= 80.0
        );
    }
    assert_eq!(
        asset_view::fit_asset_label(&mut renderer, "Short", 11.0, 180.0),
        "Short"
    );
    assert_eq!(
        asset_view::fit_asset_label(&mut renderer, "Long", 11.0, 0.0),
        ""
    );
}
