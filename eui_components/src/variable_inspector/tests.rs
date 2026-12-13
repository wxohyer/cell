use super::*;
use eui::{UiRuntime, UiScene, Widget, WidgetId};
use math::Vec2;
use uuid::Uuid;

const SIZE: Vec2 = Vec2::new(760., 300.);

fn key(value: u128) -> Uuid {
    Uuid::from_u128(value)
}

fn paused(id: u128, capture: u128, session: u128) -> VariableInspectorContext {
    VariableInspectorContext {
        id: key(id),
        capture: key(capture),
        comparison_session: key(session),
        kind: VariableInspectorContextKind::Paused,
        reason: "Breakpoint".into(),
        instance: "Robot".into(),
        frame: Some("Update".into()),
    }
}

fn row(
    id: u128,
    parent: Option<u128>,
    name: &str,
    type_name: &str,
    value: VariableInspectorValue,
) -> VariableInspectorRow {
    VariableInspectorRow {
        id: key(id),
        parent: parent.map(key),
        name: name.into(),
        type_name: type_name.into(),
        value,
        comparison_scope: None,
        children: VariableInspectorChildren::Complete,
        default_expanded: false,
    }
}

fn public(id: u128, parent: Option<u128>, name: &str, value: &str) -> VariableInspectorRow {
    row(
        id,
        parent,
        name,
        "Float",
        VariableInspectorValue::Public(value.into()),
    )
}

fn lazy_root() -> VariableInspectorRow {
    let mut branch = row(
        1,
        None,
        "Points",
        "Points[]",
        VariableInspectorValue::Summary("120 points".into()),
    );
    branch.children = VariableInspectorChildren::Lazy;
    branch
}

struct Harness {
    runtime: UiRuntime,
    id: WidgetId,
}

impl Harness {
    fn new(context: VariableInspectorContext, rows: Vec<VariableInspectorRow>) -> Self {
        let mut inspector = VariableInspector::new();
        inspector.set_context(context, rows).unwrap();
        let id = inspector.id();
        let mut harness = Self {
            runtime: UiRuntime::new(UiScene::new(inspector)),
            id,
        };
        assert!(harness.update().is_empty());
        harness
    }

    fn view<T>(&self, f: impl FnOnce(&VariableInspector) -> T) -> T {
        self.runtime
            .scene()
            .with_widget(self.id, |widget| f(widget.as_any().downcast_ref().unwrap()))
            .unwrap()
    }

    fn edit<T>(&mut self, f: impl FnOnce(&mut VariableInspector) -> T) -> T {
        self.runtime
            .scene_mut()
            .with_widget_mut(self.id, |widget| {
                f(widget.as_any_mut().downcast_mut().unwrap())
            })
            .unwrap()
    }

    fn update(&mut self) -> Vec<VariableInspectorAction> {
        let frame = self.runtime.update(SIZE);
        if frame.actions.is_empty() {
            return Vec::new();
        }
        self.edit(|inspector| {
            frame
                .actions
                .iter()
                .filter_map(|action| inspector.handle_action(action))
                .collect()
        })
    }

    fn install(&mut self, context: VariableInspectorContext, rows: Vec<VariableInspectorRow>) {
        self.edit(|inspector| inspector.set_context(context, rows).unwrap());
        self.update();
    }

    fn focus(&mut self, id: WidgetId) {
        self.runtime.focus_widget(id);
        self.update();
        assert_eq!(self.runtime.scene().focused_widget(), Some(id));
    }

    fn select_row(&mut self, row: u128) -> Vec<VariableInspectorAction> {
        let bounds = self.view(|inspector| inspector.grid().row_bounds(key(row)).unwrap());
        self.runtime.pointer_moved((bounds.min + bounds.max) * 0.5);
        self.runtime.pointer_pressed();
        self.runtime.pointer_released();
        self.update()
    }

    fn visible(&self, row: u128) -> bool {
        self.view(|inspector| inspector.grid().row_bounds(key(row)).is_some())
    }
}

#[test]
fn actual_text_input_filters_loaded_names_and_types_and_restores_collapsed_ancestors() {
    let hrows = vec![
        row(1, None, "Locals", "", VariableInspectorValue::Group),
        row(
            2,
            Some(1),
            "Motion",
            "Vector",
            VariableInspectorValue::Summary("3 fields".into()),
        ),
        public(3, Some(2), "Speed", "12"),
        row(
            4,
            Some(1),
            "Direction",
            "Quaternion",
            VariableInspectorValue::Unavailable,
        ),
        row(5, None, "Pin Watch", "", VariableInspectorValue::Group),
    ];
    let mut h = Harness::new(paused(10, 11, 12), hrows);
    assert!(h.visible(1));
    assert!(!h.visible(3));
    h.focus(h.view(VariableInspector::search_id));

    h.runtime.insert_text("float");
    assert!(h.update().is_empty());
    h.update();
    assert!(h.visible(1));
    assert!(h.visible(2));
    assert!(h.visible(3));
    assert!(!h.visible(4));
    assert!(!h.visible(5));
    assert!(h.view(|inspector| inspector.status.text().contains("仅筛选已加载的 5 项")));

    for _ in "float".chars() {
        h.runtime.backspace();
        h.update();
    }
    h.update();
    assert!(h.visible(5));
    assert!(!h.visible(2));
    assert!(!h.visible(3));

    h.runtime.insert_text("SPEED");
    assert!(h.update().is_empty());
    h.update();
    assert!(h.visible(3));
    assert!(!h.visible(4));
}

#[test]
fn type_markers_only_attach_to_accepted_rows_in_the_current_capture() {
    let mut inspector = VariableInspector::new();
    let root = eui::ThemedMarker {
        light: eui::Theme::light().palette.accent,
        dark: eui::Theme::dark().palette.accent,
    };
    let child = eui::ThemedMarker {
        light: eui::Theme::light().palette.text,
        dark: eui::Theme::dark().palette.text,
    };
    inspector
        .set_context_with_type_markers(
            paused(10, 11, 12),
            vec![lazy_root()],
            BTreeMap::from([(key(1), root)]),
        )
        .unwrap();
    let request = inspector.request_children(key(1)).unwrap();
    let page = || VariableInspectorPage {
        rows: vec![public(2, Some(1), "x", "3")],
        next_cursor: None,
    };
    let markers = || BTreeMap::from([(key(1), child), (key(2), child)]);
    assert!(
        inspector
            .apply_page_with_type_markers(&request, Ok(page()), markers())
            .unwrap()
    );
    assert_eq!(inspector.grid().cell_marker(key(1), 2), Some(root));
    assert_eq!(inspector.grid().cell_marker(key(2), 2), Some(child));
    assert_eq!(inspector.grid().cell_marker(key(2), 1), None);

    inspector
        .set_context(paused(20, 21, 12), vec![lazy_root()])
        .unwrap();
    assert!(
        !inspector
            .apply_page_with_type_markers(&request, Ok(page()), markers())
            .unwrap()
    );
    assert_eq!(inspector.grid().cell_marker(key(1), 2), None);
    assert_eq!(inspector.grid().cell_marker(key(2), 2), None);
}

#[test]
fn actual_tree_navigation_reads_once_and_late_pages_cannot_change_another_context() {
    let mut h = Harness::new(paused(10, 11, 12), vec![lazy_root()]);
    assert!(h.select_row(1).iter().any(|action| matches!(action, VariableInspectorAction::SelectionChanged(Some(id)) if *id == key(1))));
    h.runtime.move_right();
    let actions = h.update();
    let [VariableInspectorAction::Read(first)] = actions.as_slice() else {
        panic!("Expected a child request after keyboard expansion");
    };
    assert_eq!(first.parent, key(1));
    assert_eq!(first.context, key(10));
    assert_eq!(first.cursor, None);
    assert!(first.limit > 0);
    assert!(
        h.edit(|inspector| inspector.request_children(key(1)))
            .is_none()
    );

    let first_page = || VariableInspectorPage {
        rows: (0..64)
            .map(|index| public(index + 2, Some(1), &format!("[{index}]"), "16"))
            .collect(),
        next_cursor: Some(64),
    };
    let mut wrong_request = *first;
    wrong_request.cursor = Some(1);
    assert!(!h.edit(|inspector| {
        inspector
            .apply_page(&wrong_request, Ok(first_page()))
            .unwrap()
    }));
    assert!(!h.visible(2));
    assert!(h.edit(|inspector| inspector.apply_page(first, Ok(first_page())).unwrap()));
    h.update();
    assert!(h.visible(2));
    assert!(!h.edit(|inspector| inspector.apply_page(first, Ok(first_page())).unwrap()));

    h.focus(h.view(VariableInspector::load_more_id));
    h.runtime.activate();
    let actions = h.update();
    let [VariableInspectorAction::Read(next)] = actions.as_slice() else {
        panic!("Expected one next-page request after activating Load More");
    };
    assert_eq!(next.cursor, Some(64));
    assert_ne!(next.id, first.id);
    assert!(
        h.edit(|inspector| inspector.request_children(key(1)))
            .is_none()
    );
    h.install(paused(20, 11, 12), vec![lazy_root()]);
    assert!(!h.edit(|inspector| {
        inspector
            .apply_page(
                next,
                Ok(VariableInspectorPage {
                    rows: vec![public(3, Some(1), "[64]", "99")],
                    next_cursor: None,
                }),
            )
            .unwrap()
    }));
    assert!(!h.visible(2));
    assert!(!h.visible(3));
}

fn comparison_rows(
    member: &str,
    local: &str,
    local_scope: u128,
    secret: VariableInspectorValue,
) -> Vec<VariableInspectorRow> {
    let mut member = public(1, None, "Speed", member);
    member.comparison_scope = Some(key(100));
    let mut local = public(2, None, "Counter", local);
    local.comparison_scope = Some(key(local_scope));
    let mut secret = row(3, None, "Secret", "String", secret);
    secret.comparison_scope = Some(key(100));
    vec![
        member,
        local,
        secret,
        row(4, None, "Pin", "Float", VariableInspectorValue::Unevaluated),
    ]
}

fn accessible_row(h: &Harness, name: &str) -> eui::WidgetSemantics {
    use eui::BoundedSemanticsWidget;

    fn find(nodes: Vec<eui::SemanticsNode>, name: &str) -> Option<eui::WidgetSemantics> {
        for node in nodes {
            if node.semantics.label.as_deref() == Some(name) {
                return Some(node.semantics);
            }
            if let Some(item) = find(node.children, name) {
                return Some(item);
            }
        }
        None
    }

    h.view(|inspector| find(inspector.grid().semantics_children(), name))
        .unwrap_or_else(|| panic!("Missing accessible row {name}"))
}

#[test]
fn comparison_uses_stable_session_and_scope_and_never_exposes_hidden_previous_text() {
    let hidden_text = "old private contents";
    let mut h = Harness::new(
        paused(10, 11, 12),
        comparison_rows(
            "12",
            "4",
            101,
            VariableInspectorValue::Public(hidden_text.into()),
        ),
    );
    assert!(h.view(|inspector| inspector.previous_value(key(1)).is_none()));
    h.install(
        paused(20, 21, 12),
        comparison_rows("16", "9", 102, VariableInspectorValue::Hidden),
    );
    assert!(h.view(|inspector| {
        inspector.previous_value(key(1)) == Some(&VariableInspectorValue::Public("12".into()))
    }));
    assert!(h.view(|inspector| inspector.previous_value(key(2)).is_none()));
    assert!(h.view(|inspector| inspector.previous_value(key(3)).is_none()));
    assert!(h.view(|inspector| inspector.previous_value(key(4)).is_none()));

    let speed = accessible_row(&h, "Speed").value.unwrap();
    assert!(speed.contains("16"));
    assert!(speed.contains("已变化"));
    let secret = accessible_row(&h, "Secret").value.unwrap();
    assert!(secret.contains("已隐藏"));
    assert!(!secret.contains(hidden_text));
    assert!(!secret.contains("已变化"));
    assert!(accessible_row(&h, "Pin").value.unwrap().contains("未求值"));

    h.select_row(1);
    h.focus(h.view(VariableInspector::previous_button_id));
    h.runtime.activate();
    assert!(h.update().is_empty());
    assert!(h.view(|inspector| inspector.details.text().contains("前值 12")));
    h.select_row(3);
    assert!(h.view(|inspector| !inspector.details.text().contains(hidden_text)));

    h.focus(h.view(VariableInspector::changed_only_id));
    h.runtime.activate();
    assert!(h.update().is_empty());
    h.update();
    assert!(h.visible(1));
    assert!(!h.visible(2));
    assert!(!h.visible(3));
    assert!(!h.visible(4));

    h.install(
        paused(30, 31, 32),
        comparison_rows("25", "10", 102, VariableInspectorValue::Hidden),
    );
    assert!(h.view(|inspector| inspector.previous_value(key(1)).is_none()));
    assert!(h.visible(1));
    assert!(
        !accessible_row(&h, "Speed")
            .value
            .unwrap()
            .contains("已变化")
    );
}

#[test]
fn retained_rows_remain_readable_and_retire_pending_requests() {
    let mut speed = public(3, None, "Speed", "12");
    speed.comparison_scope = Some(key(100));
    let mut h = Harness::new(paused(10, 11, 12), vec![lazy_root(), speed.clone()]);
    let pending = h
        .edit(|inspector| inspector.request_children(key(1)))
        .unwrap();
    h.edit(VariableInspector::retain);
    h.update();
    assert!(h.visible(1));
    assert!(h.view(|inspector| inspector.status.text().contains("上次暂停值")));
    assert!(
        h.edit(|inspector| inspector.request_children(key(1)))
            .is_none()
    );
    assert!(!h.edit(|inspector| {
        inspector
            .apply_page(
                &pending,
                Ok(VariableInspectorPage {
                    rows: vec![public(2, Some(1), "[0]", "16")],
                    next_cursor: None,
                }),
            )
            .unwrap()
    }));
    assert!(!h.visible(2));

    let mut fault = paused(20, 21, 12);
    fault.kind = VariableInspectorContextKind::Fault;
    speed.value = VariableInspectorValue::Public("24".into());
    h.install(fault, vec![speed]);
    assert!(!h.visible(1));
    assert!(h.view(|inspector| inspector.status.text().contains("故障时")));
    let fault_speed = accessible_row(&h, "Speed").value.unwrap();
    assert!(fault_speed.contains("24"));
    assert!(!fault_speed.contains("已变化"));
    assert!(h.view(|inspector| inspector.previous_value(key(3)).is_none()));

    h.edit(VariableInspector::clear);
    h.update();
    assert_eq!(h.view(|inspector| inspector.grid().visible_row_count()), 0);
}

#[test]
fn large_loaded_inspection_mounts_no_row_widgets_and_only_paints_the_viewport() {
    let rows = (1..=200)
        .map(|id| public(id, None, &format!("Value {id}"), "12"))
        .collect();
    let mut h = Harness::new(paused(1_000, 1_001, 1_002), rows);
    assert_eq!(
        h.view(|inspector| inspector.grid().visible_row_count()),
        200
    );
    h.focus(h.view(|inspector| inspector.grid().id()));
    for expected in [1, 200] {
        if expected == 200 {
            h.runtime.move_to_end();
            h.update();
        }
        assert!(h.visible(expected));
        let stats = h.view(|inspector| inspector.grid().paint_stats());
        assert!((1..=20).contains(&stats.visited_rows), "{stats:?}");
        assert!(stats.laid_out_cells < 100, "{stats:?}");
        assert_eq!(stats.mounted_rows, 0);
    }
}

#[test]
fn oversized_replacement_and_page_preserve_the_current_rows() {
    let mut inspector = VariableInspector::new();
    inspector
        .set_context(paused(10, 11, 12), vec![lazy_root()])
        .unwrap();
    let oversized = (1..=model::MAX_ROWS + 1)
        .map(|id| public(id as u128, None, "Value", "12"))
        .collect();
    assert_eq!(
        inspector.set_context(paused(20, 21, 12), oversized),
        Err(VariableInspectorModelError::BudgetExceeded)
    );
    assert_eq!(inspector.grid().visible_row_count(), 1);
    let request = inspector.request_children(key(1)).unwrap();
    assert_eq!(request.context, key(10));
    let too_many = VariableInspectorPage {
        rows: (2..)
            .take(request.limit + 1)
            .map(|id| public(id, Some(1), "Element", "12"))
            .collect(),
        next_cursor: None,
    };
    assert_eq!(
        inspector.apply_page(&request, Ok(too_many)),
        Err(VariableInspectorModelError::InvalidPage)
    );
    assert_eq!(inspector.grid().visible_row_count(), 1);
    assert_eq!(inspector.grid().is_expanded(key(1)), Some(false));
}

#[test]
fn permission_denial_retires_the_whole_view_and_all_other_pending_reads() {
    let mut other = lazy_root();
    other.id = key(2);
    let mut h = Harness::new(
        paused(10, 11, 12),
        vec![lazy_root(), other, public(3, None, "Former value", "42")],
    );
    let denied = h
        .edit(|inspector| inspector.request_children(key(1)))
        .unwrap();
    let pending = h
        .edit(|inspector| inspector.request_children(key(2)))
        .unwrap();
    assert!(h.edit(|inspector| {
        inspector
            .apply_page(&denied, Err(VariableInspectorReadError::PermissionDenied))
            .unwrap()
    }));
    h.update();
    assert_eq!(h.view(|inspector| inspector.grid().visible_row_count()), 0);
    assert!(h.view(|inspector| inspector.status.text().contains("查看权限已失效")));
    assert!(!h.edit(|inspector| {
        inspector
            .apply_page(
                &pending,
                Ok(VariableInspectorPage {
                    rows: vec![public(4, Some(2), "[0]", "16")],
                    next_cursor: None,
                }),
            )
            .unwrap()
    }));
}
