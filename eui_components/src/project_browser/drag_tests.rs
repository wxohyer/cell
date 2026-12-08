use eui::WidgetSurface;
use super::*;
use crate::{ProjectExplorerCapabilities, project_drag::MAX_PENDING_DROPS};
use eui::{OverlayKind, OverlayPointerPolicy, UiFrame, UiRuntime, UiScene};

fn entry(source: &str, key: &str) -> ProjectBrowserEntryRef {
    ProjectBrowserEntryRef {
        source_id: source.into(),
        entry_key: key.into(),
    }
}

fn item(key: &str, parent: Option<&str>, kind: ProjectExplorerItemKind) -> ProjectExplorerItem {
    ProjectExplorerItem {
        key: key.into(),
        parent_key: parent.map(str::to_owned),
        label: key.into(),
        secondary: None,
        tooltip: None,
        kind,
        state: ProjectExplorerItemState::Clean,
        capabilities: ProjectExplorerCapabilities {
            create: true,
            rename: true,
            duplicate: true,
            delete: true,
            ..Default::default()
        },
    }
}

fn model() -> ProjectExplorerModel {
    ProjectExplorerModel {
        generation: 1,
        state: ProjectExplorerState::Ready,
        title: "Drag project".into(),
        items: vec![
            item("root", None, ProjectExplorerItemKind::ProjectRoot),
            item("assets", Some("root"), ProjectExplorerItemKind::Folder),
            item("folder", Some("assets"), ProjectExplorerItemKind::Folder),
            item("a", Some("assets"), ProjectExplorerItemKind::Prefab),
            item("b", Some("assets"), ProjectExplorerItemKind::Prefab),
        ],
        ..Default::default()
    }
}

fn target(entries: Vec<ProjectBrowserEntryRef>) -> ProjectBrowserDropTarget {
    ProjectBrowserDropTarget {
        id: "scene:one".into(),
        bounds: rect_xywh(740., 70., 420., 420.),
        accepted_entries: entries,
    }
}

struct Harness {
    runtime: UiRuntime,
    id: WidgetId,
    size: Vec2,
}
impl Harness {
    fn new(mode: ProjectBrowserViewMode, tree_only: bool) -> Self {
        let mut browser = ProjectBrowser::new();
        browser.set_model(model()).unwrap();
        browser.restore(&ProjectBrowserState {
            current_location: Some(ProjectBrowserLocation {
                source_id: "project".into(),
                entry_key: "assets".into(),
            }),
            selected_entry: Some(entry("project", "a")),
            selected_entries: vec![entry("project", "a")],
            expanded_source_locations: vec![
                ProjectBrowserLocation {
                    source_id: "project".into(),
                    entry_key: "root".into(),
                },
                ProjectBrowserLocation {
                    source_id: "project".into(),
                    entry_key: "assets".into(),
                },
            ],
            asset_view_visible: !tree_only,
            view_mode: mode,
            ..Default::default()
        });
        browser
            .set_drop_targets(vec![target(vec![
                entry("project", "a"),
                entry("project", "b"),
            ])])
            .unwrap();
        let id = browser.id();
        let frame = eui::Frame::none().with_inner_margin(eui::Margin::new(20., 520., 30., 30.));
        let scene = UiScene::new(eui::FrameContainer::new(frame, Box::new(browser)));
        let mut harness = Self {
            runtime: UiRuntime::new(scene),
            id,
            size: Vec2::new(1200., 600.),
        };
        harness.tick();
        harness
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
    fn point(&self, source: &str, key: &str) -> Vec2 {
        self.browser(|browser| {
            let bounds = browser
                .entry_bounds(&entry(source, key))
                .expect("entry must be visibly laid out");
            (bounds.min + bounds.max) * 0.5
        })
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
    fn begin(&mut self, source: Vec2, position: Vec2) {
        self.runtime.pointer_moved(source);
        self.runtime.pointer_pressed();
        self.runtime.pointer_moved(position);
        self.tick();
    }
    fn release(&mut self, position: Vec2) -> Vec<ProjectBrowserAction> {
        self.runtime.pointer_moved(position);
        self.runtime.pointer_released();
        self.tick()
    }
    fn cleared(&self) {
        self.browser(|browser| {
            assert!(browser.drag_state.drag.candidate.is_none());
            assert!(browser.drag_state.drag.entries.is_empty());
            assert!(!browser.drag_has_target());
        });
        assert!(!self.runtime.scene().overlay_manager().entries().iter()
            .any(|overlay| overlay.owner == self.id && overlay.kind == OverlayKind::DragPreview));
    }
}

fn drops(actions: Vec<ProjectBrowserAction>) -> Vec<ProjectBrowserAction> {
    actions
        .into_iter()
        .filter(|action| {
            matches!(
                action,
                ProjectBrowserAction::Explorer {
                    action: ProjectExplorerAction::DropOnTarget { .. }
                        | ProjectExplorerAction::DropEntries { .. },
                    ..
                }
            )
        })
        .collect()
}
fn external(source: &str, keys: &[&str], position: Vec2) -> ProjectBrowserAction {
    ProjectBrowserAction::Explorer {
        source_id: source.into(),
        action: ProjectExplorerAction::DropOnTarget {
            keys: keys.iter().map(|key| (*key).into()).collect(),
            target: "scene:one".into(),
            position,
        },
    }
}

#[test]
fn pointer_tiles_list_and_tree_drag_the_down_entry_and_prepare_global_preview() {
    for (mode, tree) in [
        (ProjectBrowserViewMode::Tiles, false),
        (ProjectBrowserViewMode::List, false),
        (ProjectBrowserViewMode::List, true),
    ] {
        let mut h = Harness::new(mode, tree);
        let source = h.point("project", "b");
        let position = Vec2::new(900., 180.);
        h.begin(source, position);
        h.browser(|browser| {
            assert_eq!(
                browser.drag_payload(),
                &[entry("project", "b")],
                "drag B must never reuse selected A"
            );
            assert!(browser.drag_has_target());
            let (_, bounds, _) = browser.drag_preview().unwrap();
            let mut requests = IconRequestCollector::new(bounds, 2.);
            browser.collect_icon_requests(&mut requests);
            assert_eq!(
                requests.len(),
                1,
                "the global preview icon is prepared outside Browser clipping"
            );
        });
        let overlay = h
            .runtime
            .scene()
            .overlay_manager()
            .entries()
            .iter()
            .find(|overlay| overlay.owner == h.id && overlay.kind == OverlayKind::DragPreview)
            .unwrap();
        assert_eq!(overlay.pointer_policy, OverlayPointerPolicy::PassThrough);
        assert_eq!(overlay.bounds.min, position + Vec2::new(12., 12.));
        let released = h.release(position);
        assert!(
            !released.iter().any(|action| matches!(
                action,
                ProjectBrowserAction::Explorer {
                    action: ProjectExplorerAction::OpenPinned { .. },
                    ..
                }
            )),
            "drag release must not activate a tile"
        );
        assert_eq!(drops(released), vec![external("project", &["b"], position)]);
        h.cleared();
    }
}

#[test]
fn changed_browser_bounds_cancel_but_identical_layout_keeps_the_gesture() {
    let mut h = Harness::new(ProjectBrowserViewMode::Tiles, false);
    let position = Vec2::new(900., 180.);
    h.begin(h.point("project", "b"), position);
    h.tick();
    h.browser(|browser| assert!(!browser.drag_payload().is_empty()));
    h.size.y += 40.;
    h.tick();
    h.cleared();
    assert!(drops(h.release(position)).is_empty());
    h.begin(h.point("project", "b"), position);
    assert_eq!(
        drops(h.release(position)),
        vec![external("project", &["b"], position)]
    );

    h.begin(h.point("project", "b"), position);
    h.edit(|browser| {
        let bounds = browser.bounds();
        browser.layout(bounds.min + Vec2::new(5., 0.), bounds.size());
        assert!(browser.drag_state.drag.candidate.is_none());
    });
    assert!(drops(h.release(position)).is_empty());
}

#[test]
fn cancelled_tree_drag_does_not_select_the_original_row_on_release() {
    for escape in [false, true] {
        let mut h = Harness::new(ProjectBrowserViewMode::List, true);
        let selected = h.point("project", "a");
        h.begin(selected, selected);
        h.release(selected);
        let source = h.point("project", "b");
        h.begin(source, source + Vec2::new(10., 0.));
        if escape {
            let frame = h.runtime.scene_mut().update(
                h.size,
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position: source,
                        pressed: true,
                        released: false,
                    }),
                    cancel: true,
                    ..Default::default()
                },
            );
            assert!(h.mapped(&frame).is_empty());
        } else {
            h.edit(ProjectBrowser::cancel_drag);
        }
        let actions = h.release(source);
        assert!(actions.is_empty(), "cancelled drag produced {actions:?}");
        h.browser(|browser| assert_eq!(browser.model.state.selected_entry, Some(entry("project", "a"))));
        h.cleared();
        h.begin(source, source);
        assert!(!h.release(source).is_empty(), "a new click must still work");
    }
}

#[test]
fn pointer_below_threshold_remains_a_click_and_cancellation_does_not_activate() {
    let mut h = Harness::new(ProjectBrowserViewMode::Tiles, false);
    let source = h.point("project", "b");
    h.begin(source, source + Vec2::new(3., 0.));
    let actions = h.release(source);
    assert!(
        actions
            .iter()
            .any(|action| matches!(action, ProjectBrowserAction::Explorer {
        action: ProjectExplorerAction::Select { key }, .. } if key == "b"))
    );
    assert!(drops(actions).is_empty());
    for explicit in [false, true] {
        h.begin(source, Vec2::new(900., 180.));
        if explicit {
            h.edit(ProjectBrowser::cancel_drag);
        }
        h.runtime.pointer_left();
        assert!(drops(h.tick()).is_empty());
        assert!(drops(h.release(Vec2::new(900., 180.))).is_empty());
        h.cleared();
    }
}

#[test]
fn pointer_internal_folder_wins_over_overlapping_external_authorization() {
    let mut h = Harness::new(ProjectBrowserViewMode::Tiles, false);
    h.edit(|browser| {
        browser
            .set_drop_targets(vec![ProjectBrowserDropTarget {
                bounds: rect_xywh(0., 0., 1200., 600.),
                ..target(vec![entry("project", "a")])
            }])
            .unwrap()
    });
    let source = h.point("project", "a");
    let folder = h.point("project", "folder");
    h.begin(source, folder);
    assert_eq!(
        drops(h.release(folder)),
        vec![ProjectBrowserAction::Explorer {
            source_id: "project".into(),
            action: ProjectExplorerAction::DropEntries {
                keys: vec!["a".into()],
                destination_key: "folder".into(),
                copy: false,
            }
        }]
    );
    h.cleared();
    h.begin(source, h.point("project", "b"));
    let other = h.point("project", "b");
    assert!(
        drops(h.release(other)).is_empty(),
        "an asset row inside Browser cannot become an external target"
    );
}

#[test]
fn pointer_payload_is_complete_and_selection_changes_cannot_retarget_it() {
    let mut h = Harness::new(ProjectBrowserViewMode::Tiles, false);
    h.edit(|browser| {
        let mut state = browser.snapshot();
        state.selected_entries = vec![entry("project", "a"), entry("project", "b")];
        browser.restore(&state);
        browser
            .set_drop_targets(vec![target(vec![entry("project", "a")])])
            .unwrap();
    });
    h.tick();
    let source = h.point("project", "a");
    let position = Vec2::new(900., 180.);
    h.begin(source, position);
    assert!(
        drops(h.release(position)).is_empty(),
        "partial target eligibility cannot discard B"
    );
    h.edit(|browser| {
        browser
            .set_drop_targets(vec![target(vec![
                entry("project", "a"),
                entry("project", "b"),
            ])])
            .unwrap()
    });
    h.begin(source, position);
    h.edit(|browser| {
        let mut state = browser.snapshot();
        state.selected_entry = Some(entry("project", "b"));
        state.selected_entries = vec![entry("project", "b")];
        browser.restore(&state);
    });
    assert_eq!(
        drops(h.release(position)),
        vec![external("project", &["a", "b"], position)]
    );
}

#[test]
fn pointer_same_source_data_refresh_survives_but_changed_source_cancels_all_entries() {
    for changed in [0, 1, 2] {
        let mut h = Harness::new(ProjectBrowserViewMode::Tiles, false);
        h.edit(|browser| {
            let mut state = browser.snapshot();
            state.selected_entries = vec![entry("project", "a"), entry("project", "b")];
            browser.restore(&state);
        });
        h.tick();
        let source = h.point("project", "a");
        let position = Vec2::new(900., 180.);
        h.begin(source, position);
        h.edit(|browser| browser.set_model(model()).unwrap());
        assert_eq!(
            h.browser(|browser| browser.drag_payload().len()),
            2,
            "identical projection must not cancel a pointer drag"
        );
        let mut update = model();
        match changed {
            0 => update.items.retain(|item| item.key != "b"),
            1 => update.state = ProjectExplorerState::ReadOnly,
            _ => update.generation += 1,
        }
        h.edit(|browser| browser.set_model(update).unwrap());
        assert!(h.browser(|browser| browser.drag_payload().is_empty()));
        assert!(drops(h.release(position)).is_empty());
        h.cleared();
    }
}

#[test]
fn pointer_target_geometry_and_eligibility_are_rechecked_and_target_identity_changes_cancel() {
    let mut h = Harness::new(ProjectBrowserViewMode::Tiles, false);
    let source = h.point("project", "a");
    let position = Vec2::new(900., 180.);
    h.begin(source, position);
    h.edit(|browser| {
        browser
            .set_drop_targets(vec![ProjectBrowserDropTarget {
                bounds: rect_xywh(1000., 70., 160., 420.),
                ..target(vec![entry("project", "a")])
            }])
            .unwrap()
    });
    assert!(drops(h.release(position)).is_empty());
    h.cleared();
    h.edit(|browser| {
        browser
            .set_drop_targets(vec![target(vec![entry("project", "a")])])
            .unwrap()
    });
    h.begin(source, position);
    h.edit(|browser| {
        browser
            .set_drop_targets(vec![target(vec![entry("project", "b")])])
            .unwrap()
    });
    assert!(drops(h.release(position)).is_empty());
    h.edit(|browser| {
        browser
            .set_drop_targets(vec![target(vec![entry("project", "a")])])
            .unwrap()
    });
    h.begin(source, position);
    h.edit(|browser| {
        browser
            .set_drop_targets(vec![ProjectBrowserDropTarget {
                id: "scene:two".into(),
                ..target(vec![entry("project", "a")])
            }])
            .unwrap()
    });
    assert!(drops(h.release(position)).is_empty());
    h.cleared();
}

#[test]
fn pointer_equal_entry_keys_in_distinct_sources_keep_source_identity() {
    let mut h = Harness::new(ProjectBrowserViewMode::Tiles, false);
    h.edit(|browser| {
        browser
            .upsert_source(ProjectBrowserSourceModel {
                source: ProjectBrowserSource {
                    id: "library:test".into(),
                    label: "Library".into(),
                    origin: ProjectBrowserSourceOrigin::Library,
                    capabilities: ProjectBrowserSourceCapabilities::read_only_library(),
                },
                explorer: model(),
            })
            .unwrap();
        browser.navigate_to(ProjectBrowserLocation {
            source_id: "library:test".into(),
            entry_key: "assets".into(),
        });
        browser
            .set_drop_targets(vec![target(vec![entry("project", "b")])])
            .unwrap();
    });
    h.tick();
    let source = h.point("library:test", "b");
    let position = Vec2::new(900., 180.);
    h.begin(source, position);
    assert!(drops(h.release(position)).is_empty());
    h.edit(|browser| {
        browser
            .set_drop_targets(vec![target(vec![entry("library:test", "b")])])
            .unwrap()
    });
    h.begin(source, position);
    assert_eq!(
        drops(h.release(position)),
        vec![external("library:test", &["b"], position)]
    );
}

#[test]
fn pointer_scrolled_tiles_and_list_use_visible_global_entry_geometry() {
    for mode in [ProjectBrowserViewMode::Tiles, ProjectBrowserViewMode::List] {
        let mut h = Harness::new(mode, false);
        let mut update = model();
        for index in 0..80 {
            update.items.push(item(
                &format!("prefab-{index:03}"),
                Some("assets"),
                ProjectExplorerItemKind::Prefab,
            ));
        }
        h.edit(|browser| browser.set_model(update).unwrap());
        h.tick();
        h.edit(|browser| browser.panes.asset_scroll_mut().set_scroll_offset(Vec2::new(0., 360.)));
        h.tick();
        let selected = h.browser(|browser| {
            browser
                .asset_view()
                .items
                .iter()
                .filter(|item| item.kind == ProjectExplorerItemKind::Prefab)
                .map(|item| entry("project", &item.key))
                .find(|entry| {
                    browser
                        .entry_bounds(entry)
                        .is_some_and(|bounds| bounds.height() > 10.)
                })
                .unwrap()
        });
        let source = h.point(&selected.source_id, &selected.entry_key);
        let position = Vec2::new(900., 180.);
        h.edit(|browser| {
            browser
                .set_drop_targets(vec![target(vec![selected.clone()])])
                .unwrap()
        });
        h.begin(source, position);
        assert_eq!(
            drops(h.release(position)),
            vec![external("project", &[&selected.entry_key], position)]
        );
    }
}

#[test]
fn pointer_completed_intents_survive_later_cancel_and_queue_limit_rejects_only_new_gestures() {
    let mut h = Harness::new(ProjectBrowserViewMode::Tiles, false);
    let source = h.point("project", "a");
    let positions: Vec<_> = (0..MAX_PENDING_DROPS)
        .map(|index| Vec2::new(800. + index as f32, 180.))
        .collect();
    for &position in &positions {
        h.runtime.pointer_moved(source);
        h.runtime.pointer_pressed();
        h.runtime.pointer_moved(position);
        h.runtime.pointer_released();
    }
    // One more completed gesture cannot evict an earlier result. A later cancel also leaves the
    // already completed queue intact, even though all events arrive before actions are consumed.
    h.runtime.pointer_moved(source);
    h.runtime.pointer_pressed();
    h.runtime.pointer_moved(Vec2::new(900., 180.));
    h.runtime.pointer_released();
    h.runtime.pointer_moved(source);
    h.runtime.pointer_pressed();
    h.runtime.pointer_moved(Vec2::new(900., 180.));
    h.runtime.pointer_left();
    let frame = h.runtime.update(h.size);
    let expected = positions
        .iter()
        .map(|&position| external("project", &["a"], position))
        .collect::<Vec<_>>();
    assert_eq!(drops(h.mapped(&frame)), expected);
    assert!(
        drops(h.mapped(&frame)).is_empty(),
        "each completed intent is consumed once"
    );
    h.cleared();
    h.begin(source, Vec2::new(900., 180.));
    assert_eq!(
        drops(h.release(Vec2::new(900., 180.))),
        vec![external("project", &["a"], Vec2::new(900., 180.))]
    );
}

#[test]
fn pointer_drop_configuration_budgets_reject_atomically_without_losing_prior_authorization() {
    let mut h = Harness::new(ProjectBrowserViewMode::Tiles, false);
    let valid = target(vec![entry("project", "a")]);
    h.edit(|browser| browser.set_drop_targets(vec![valid.clone()]).unwrap());
    let invalid = vec![
        vec![ProjectBrowserDropTarget {
            id: String::new(),
            ..valid.clone()
        }],
        vec![valid.clone(), valid.clone()],
        vec![ProjectBrowserDropTarget {
            bounds: rect_xywh(0., 0., 0., 1.),
            ..valid.clone()
        }],
        vec![ProjectBrowserDropTarget {
            bounds: rect_xywh(f32::NAN, 0., 1., 1.),
            ..valid.clone()
        }],
        vec![target(vec![entry("project", "missing")])],
        vec![target(vec![entry("missing-source", "a")])],
        vec![valid.clone(); 33],
        vec![target(vec![entry("project", "a"); 65_537])],
    ];
    for targets in invalid {
        h.edit(|browser| {
            assert!(browser.set_drop_targets(targets).is_err());
            assert_eq!(browser.geometry.drop_targets, vec![valid.clone()]);
        });
    }
    let source = h.point("project", "a");
    let position = Vec2::new(900., 180.);
    h.begin(source, position);
    assert_eq!(
        drops(h.release(position)),
        vec![external("project", &["a"], position)]
    );
}
