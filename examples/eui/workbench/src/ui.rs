use std::collections::BTreeMap;

use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, FontAtlas, Label, Theme, ThemeDefinition,
    UiActionKind, UiActionValue, UiFrame, UiRuntime, UiSelectionKey, UiValue,
    WidgetFactoryRegistry, WidgetId,
};
#[cfg(test)]
use eui_components::WorkbenchViewGrid;
use eui_components::{
    SideBarHost, SideBarViewPlacement, ViewTransferKind, ViewTransferRequest, Workbench,
    WorkbenchPanelPosition, WorkbenchRegion, WorkbenchSide, WorkbenchView, WorkbenchViewGridState,
    register_declarative_factories,
};
use eui_winit::{
    EuiApplication, FrameOutput, NativeMenuGroup, NativeMenuItem, WindowChromeHitTest,
};
use math::Vec2;

const WORKBENCH_XML: &str = include_str!("../ui/workbench.eui.xml");
const WORKBENCH_CSS: &str = include_str!("../ui/workbench.eui.css");
const INITIAL_SIZE: Vec2 = Vec2::new(1440.0, 900.0);

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy)]
struct WorkbenchIds {
    workbench: WidgetId,
    workspace_search: WidgetId,
    view_grid: WidgetId,
    panel_tabs: WidgetId,
}

pub struct WorkbenchDemo {
    declarative: DeclarativeUi,
    ids: WorkbenchIds,
    initial_view_grid: WorkbenchViewGridState,
    copy_sequence: u64,
    floating_requests: Vec<ViewTransferRequest>,
    external_update_pending: bool,
}

impl WorkbenchDemo {
    pub fn new() -> Self {
        Self::new_with_size(INITIAL_SIZE)
    }

    fn new_with_size(_size: Vec2) -> Self {
        Self::new_with_theme(example_theme())
    }

    fn new_with_theme(theme: Theme) -> Self {
        let mut factories = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut factories)
            .expect("failed to register eui_components factories");
        let declarative = DeclarativeUi::new_with_theme(
            WORKBENCH_XML,
            WORKBENCH_CSS,
            &factories,
            default_view_model(),
            theme,
            FontAtlas::default(),
        )
        .expect("failed to build Workbench example");
        let ids = WorkbenchIds::from_output(declarative.output())
            .expect("Workbench example is missing required ids");
        let initial_view_grid = declarative
            .runtime()
            .scene()
            .with_widget(ids.view_grid, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui_components::WorkbenchViewGrid>()
                    .expect("view-grid id must reference WorkbenchViewGrid")
                    .snapshot()
            })
            .expect("Workbench view grid must exist in the scene");
        let mut demo = Self {
            declarative,
            ids,
            initial_view_grid,
            copy_sequence: 1,
            floating_requests: Vec::new(),
            external_update_pending: false,
        };
        demo.with_workbench(|workbench| {
            let chrome = workbench.chrome_mut();
            chrome.application_name = "Cell Workbench".into();
            chrome.command_center_text = "Search workspace".into();
            chrome.status_left = "main*    0 errors    0 warnings".into();
            chrome.status_right = "UTF-8    Ln 42, Col 18".into();
        });
        if let Ok(preset) = std::env::var("CELL_WORKBENCH_PRESET") {
            demo.apply_preset(&preset);
        }
        if let Ok(view) = std::env::var("CELL_WORKBENCH_FLOAT_ON_START") {
            demo.request_floating_view(&view);
        }
        demo
    }

    fn with_workbench(&mut self, apply: impl FnOnce(&mut Workbench)) -> bool {
        let mut changed = false;
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.workbench, |widget| {
                if let Some(workbench) = widget.as_any_mut().downcast_mut::<Workbench>() {
                    apply(workbench);
                    changed = true;
                }
            });
        changed
    }

    fn set_status(&mut self, message: impl Into<String>) {
        self.declarative
            .view_model_mut()
            .insert("workbench.status".into(), UiValue::Text(message.into()));
    }

    fn with_view_grid(
        &mut self,
        apply: impl FnOnce(&mut eui_components::WorkbenchViewGrid),
    ) -> bool {
        let mut changed = false;
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.view_grid, |widget| {
                if let Some(grid) = widget
                    .as_any_mut()
                    .downcast_mut::<eui_components::WorkbenchViewGrid>()
                {
                    apply(grid);
                    changed = true;
                }
            });
        changed
    }

    fn execute(&mut self, command: &str) -> bool {
        if command == "float-workbench-view" {
            return self.request_floating_view("workbench-rs");
        }
        if matches!(
            command,
            "maximize-main-group"
                | "expand-main-group"
                | "toggle-split-view"
                | "toggle-split-axis"
                | "pin-workbench-view"
        ) {
            let mut status = String::new();
            let changed = self.with_view_grid(|grid| match command {
                "maximize-main-group" => {
                    grid.toggle_maximize_group("main");
                    status = format!("Main Group maximized: {}", grid.maximized_group().is_some());
                }
                "expand-main-group" => {
                    grid.toggle_expand_group("main");
                    status = format!("Main Group expanded: {}", grid.expanded_group().is_some());
                }
                "toggle-split-view" => {
                    let visible = grid
                        .split_in_group_state("workbench-rs")
                        .is_some_and(|split| split.visible);
                    grid.set_split_in_group("workbench-rs", !visible);
                    status = format!("Split in Group: {}", !visible);
                }
                "toggle-split-axis" => {
                    grid.toggle_split_in_group_axis("workbench-rs");
                    status = "Split in Group axis toggled".to_owned();
                }
                "pin-workbench-view" => {
                    let pinned = grid.is_view_pinned("workbench-rs").unwrap_or(false);
                    grid.pin_view("workbench-rs", !pinned);
                    status = format!("workbench.rs pinned: {}", !pinned);
                }
                _ => unreachable!("view command was matched"),
            });
            if changed {
                self.set_status(status);
            }
            return changed;
        }
        if command == "reset-view-layout" {
            let state = self.initial_view_grid.clone();
            let reset = self.with_view_grid(|grid| {
                grid.restore(&state);
            });
            if reset {
                self.set_status("Editor View groups reset");
            }
            return reset;
        }
        let mut message = None;
        let changed = self.with_workbench(|workbench| match command {
            "toggle-primary" => {
                workbench.toggle_primary_side_bar();
                message = Some("Primary Side Bar visibility toggled".to_owned());
            }
            "toggle-secondary" => {
                workbench.toggle_secondary_side_bar();
                message = Some("Secondary Side Bar visibility toggled".to_owned());
            }
            "toggle-panel" => {
                workbench.toggle_panel();
                message = Some("Panel visibility toggled".to_owned());
            }
            "move-primary" => {
                let side = match workbench.layout_state().primary_side {
                    WorkbenchSide::Left => WorkbenchSide::Right,
                    WorkbenchSide::Right => WorkbenchSide::Left,
                };
                workbench.set_primary_side(side);
                message = Some(format!("Primary Side Bar moved to {side:?}"));
            }
            "panel-bottom" => {
                workbench.set_panel_position(WorkbenchPanelPosition::Bottom);
                workbench.set_region_visible(WorkbenchRegion::Panel, true);
                message = Some("Panel moved to Bottom".to_owned());
            }
            "panel-left" => {
                workbench.set_panel_position(WorkbenchPanelPosition::Left);
                workbench.set_region_visible(WorkbenchRegion::Panel, true);
                message = Some("Panel moved to Left".to_owned());
            }
            "panel-right" => {
                workbench.set_panel_position(WorkbenchPanelPosition::Right);
                workbench.set_region_visible(WorkbenchRegion::Panel, true);
                message = Some("Panel moved to Right".to_owned());
            }
            "maximize-panel" => {
                let maximized = !workbench.layout_state().panel_maximized;
                workbench.set_panel_maximized(maximized);
                message = Some(if maximized {
                    "Panel maximized".to_owned()
                } else {
                    "Panel restored".to_owned()
                });
            }
            "center-editor" => {
                let centered = !workbench.layout_state().centered_layout;
                workbench.set_centered_layout(centered);
                message = Some(if centered {
                    "Centered editor layout enabled".to_owned()
                } else {
                    "Centered editor layout disabled".to_owned()
                });
            }
            "toggle-activity" => {
                let visible = !workbench.layout_state().activity_bar_visible;
                workbench.set_region_visible(WorkbenchRegion::ActivityBar, visible);
                message = Some("Activity Bar visibility toggled".to_owned());
            }
            "reset-layout" => {
                workbench.reset_layout();
                message = Some("Workbench layout reset".to_owned());
            }
            _ => {}
        });
        if let Some(message) = message {
            self.set_status(message);
        }
        changed
    }

    fn apply_preset(&mut self, preset: &str) -> bool {
        if !matches!(
            preset,
            "primary-right"
                | "panel-left"
                | "panel-right"
                | "primary-right-panel-right"
                | "centered"
                | "merged-views"
        ) {
            return false;
        }
        let changed = self.with_workbench(|workbench| match preset {
            "primary-right" => workbench.set_primary_side(WorkbenchSide::Right),
            "panel-left" => workbench.set_panel_position(WorkbenchPanelPosition::Left),
            "panel-right" => workbench.set_panel_position(WorkbenchPanelPosition::Right),
            "primary-right-panel-right" => {
                workbench.set_primary_side(WorkbenchSide::Right);
                workbench.set_panel_position(WorkbenchPanelPosition::Right);
            }
            "centered" => workbench.set_centered_layout(true),
            "merged-views" => {
                let page = workbench
                    .panel_mut()
                    .as_any_mut()
                    .downcast_mut::<SideBarHost>()
                    .and_then(|host| host.take_page("terminal"));
                if let Some(page) = page
                    && let Some(host) = workbench
                        .secondary_side_bar_mut()
                        .as_any_mut()
                        .downcast_mut::<SideBarHost>()
                {
                    host.merge_page_into("outline", page, SideBarViewPlacement::Bottom);
                    host.set_active_key("outline");
                }
            }
            _ => unreachable!("preset was validated"),
        });
        if changed {
            self.set_status(format!("Visual QA preset: {preset}"));
        }
        changed
    }

    fn handle_view_transfer_request(&mut self) -> bool {
        let mut request = None;
        self.with_view_grid(|grid| request = grid.take_transfer_request());
        let Some(request) = request else {
            return false;
        };
        match request.kind {
            ViewTransferKind::Copy => {
                let key = format!("{}-copy-{}", request.view, self.copy_sequence);
                self.copy_sequence += 1;
                let title = format!("{} (copy)", request.view);
                let content = Box::new(Label::new(format!(
                    "Application-created copy of {}",
                    request.view
                )));
                let view = WorkbenchView::new(key, title, content).closable(true);
                let mut completed = false;
                self.with_view_grid(|grid| completed = grid.complete_copy(&request, view));
                if completed {
                    self.set_status("Alt drag copy completed by application");
                }
                completed
            }
            ViewTransferKind::Float => {
                self.floating_requests.push(request.clone());
                self.set_status(format!("Opening Floating Window for {}", request.view));
                true
            }
        }
    }

    pub(crate) fn take_floating_requests(&mut self) -> Vec<ViewTransferRequest> {
        std::mem::take(&mut self.floating_requests)
    }

    pub(crate) fn request_floating_view(&mut self, view: &str) -> bool {
        let mut queued = false;
        self.with_view_grid(|grid| queued = grid.request_float(view));
        queued && self.handle_view_transfer_request()
    }

    pub(crate) fn detach_floating_view(
        &mut self,
        request: &ViewTransferRequest,
    ) -> Option<WorkbenchView> {
        let mut view = None;
        self.with_view_grid(|grid| view = grid.detach_view(&request.view));
        view
    }

    pub(crate) fn restore_floating_view(&mut self, return_group: &str, view: WorkbenchView) {
        let mut restored = false;
        self.with_view_grid(|grid| {
            let target = if grid.group_view_keys(return_group).is_some() {
                return_group
            } else {
                "main"
            };
            restored = grid.add_view(target, view);
        });
        if restored {
            self.set_status("Floating View returned to the main Workbench");
            self.external_update_pending = true;
        }
    }

    pub(crate) fn report_floating_error(&mut self, error: &anyhow::Error) {
        self.set_status(format!("Floating Window failed: {error}"));
        self.external_update_pending = true;
    }
}

impl Default for WorkbenchDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl EuiApplication for WorkbenchDemo {
    fn init() -> Self {
        Self::new()
    }

    fn runtime(&self) -> &UiRuntime {
        self.declarative.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.declarative.runtime_mut()
    }

    fn native_menu_groups(&self) -> Vec<NativeMenuGroup> {
        vec![
            NativeMenuGroup::new(
                "Side Bars",
                [
                    NativeMenuItem::new("toggle-primary", "Toggle Primary Side Bar"),
                    NativeMenuItem::new("toggle-secondary", "Toggle Secondary Side Bar"),
                    NativeMenuItem::new("move-primary", "Move Primary Side Bar"),
                    NativeMenuItem::new("toggle-activity", "Toggle Activity Bar"),
                ],
            ),
            NativeMenuGroup::new(
                "Panel",
                [
                    NativeMenuItem::new("toggle-panel", "Toggle Panel"),
                    NativeMenuItem::new("panel-bottom", "Move Panel to Bottom"),
                    NativeMenuItem::new("panel-left", "Move Panel to Left"),
                    NativeMenuItem::new("panel-right", "Move Panel to Right"),
                    NativeMenuItem::new("maximize-panel", "Maximize Panel"),
                    NativeMenuItem::new("center-editor", "Toggle Centered Editor"),
                    NativeMenuItem::new("reset-layout", "Reset Workbench Layout"),
                ],
            ),
            NativeMenuGroup::new(
                "View Groups",
                [
                    NativeMenuItem::new("maximize-main-group", "Maximize Main Group"),
                    NativeMenuItem::new("expand-main-group", "Expand Main Group"),
                    NativeMenuItem::new("toggle-split-view", "Toggle Split View"),
                    NativeMenuItem::new("toggle-split-axis", "Toggle Split Axis"),
                    NativeMenuItem::new("pin-workbench-view", "Pin Workbench View"),
                    NativeMenuItem::new("float-workbench-view", "Float Workbench View"),
                    NativeMenuItem::new("reset-view-layout", "Reset View Layout"),
                ],
            ),
        ]
    }

    fn handle_native_menu_command(&mut self, command: &str) -> bool {
        self.execute(command)
    }

    fn window_chrome_hit_test(&self, position: Vec2, _window_size: Vec2) -> WindowChromeHitTest {
        let drag_region = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.workbench, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .is_some_and(|workbench| workbench.is_title_bar_drag_region(position))
            })
            .unwrap_or(false);
        if drag_region {
            WindowChromeHitTest::DragRegion
        } else {
            WindowChromeHitTest::Client
        }
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        self.declarative
            .runtime_mut()
            .update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut changed = self.declarative.capture_bindings(&frame) || self.external_update_pending;
        self.external_update_pending = false;
        for action in &frame.actions {
            if action.kind == UiActionKind::Activated
                && let Some(command) = self
                    .declarative
                    .command_for(action.source)
                    .map(str::to_owned)
            {
                changed |= self.execute(&command);
            } else if action.kind == UiActionKind::Resized && action.source == self.ids.workbench {
                self.set_status(format!("Workbench region resized: {:?}", action.value));
                changed = true;
            } else if action.kind == UiActionKind::Submitted
                && action.source == self.ids.workspace_search
            {
                self.set_status(format!("Quick Access submitted: {:?}", action.value));
                changed = true;
            } else if action.kind == UiActionKind::CloseRequested
                && let UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(view)),
                    ..
                } = &action.value
            {
                let mut closed = false;
                self.with_view_grid(|grid| closed = grid.close_view(view));
                if closed {
                    self.set_status(format!("View closed: {view}"));
                    changed = true;
                }
            } else if action.kind == UiActionKind::Moved && action.source == self.ids.view_grid {
                self.set_status("View moved · layout state updated");
                changed = true;
            } else if action.kind == UiActionKind::Moved && action.source == self.ids.workbench {
                self.set_status("Side Bar View moved between Primary and Secondary hosts");
                changed = true;
            } else if action.kind == UiActionKind::Custom && action.source == self.ids.view_grid {
                changed |= self.handle_view_transfer_request();
            }
        }
        let mesh_changed = changed || frame.mesh_changed;
        let mesh = if changed {
            self.declarative.apply_bindings();
            self.declarative.runtime_mut().render(size)
        } else {
            frame.mesh
        };
        FrameOutput::new(mesh, mesh_changed)
    }
}

fn default_view_model() -> BTreeMap<String, UiValue> {
    BTreeMap::from([
        (
            "workbench.status".into(),
            UiValue::Text("Ready · layout commands are available in the system menu".into()),
        ),
        ("workbench.search".into(), UiValue::Text(String::new())),
    ])
}

fn example_theme() -> Theme {
    let definition = match std::env::var("CELL_WORKBENCH_THEME").as_deref() {
        Ok("light") => ThemeDefinition::light(),
        _ => ThemeDefinition::dark(),
    };
    definition
        .resolve()
        .expect("Workbench example theme must remain valid")
}

impl WorkbenchIds {
    fn from_output(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "WorkbenchExample".into(),
                message: format!("required id '{name}' is missing"),
            })
        };
        Ok(Self {
            workbench: id("workbench")?,
            workspace_search: id("workspace-search")?,
            view_grid: id("view-grid")?,
            panel_tabs: id("panel-tabs")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{AutoComplete, PointerState, UiInput, UiScene, Widget};

    fn has_widget_type<T: 'static>(scene: &UiScene, id: WidgetId) -> bool {
        scene
            .with_widget(id, |widget| widget.as_any().downcast_ref::<T>().is_some())
            .unwrap_or(false)
    }

    #[test]
    fn example_builds_workbench_view_grid_and_panel_tabs() {
        let demo = WorkbenchDemo::new_with_size(INITIAL_SIZE);
        let scene = demo.declarative.runtime().scene();
        assert!(has_widget_type::<Workbench>(scene, demo.ids.workbench));
        assert!(has_widget_type::<AutoComplete>(
            scene,
            demo.ids.workspace_search
        ));
        assert!(has_widget_type::<WorkbenchViewGrid>(
            scene,
            demo.ids.view_grid
        ));
        assert!(has_widget_type::<SideBarHost>(scene, demo.ids.panel_tabs));
    }

    #[test]
    fn system_menu_replaces_the_three_layout_control_rows() {
        let demo = WorkbenchDemo::new_with_size(INITIAL_SIZE);
        let groups = demo.native_menu_groups();
        assert_eq!(
            groups
                .iter()
                .map(|group| group.title.as_str())
                .collect::<Vec<_>>(),
            vec!["Side Bars", "Panel", "View Groups"]
        );
        assert!(!WORKBENCH_XML.contains("wb-layout-toolbar"));
        assert!(!WORKBENCH_XML.contains("wb-toolbar-button"));
    }

    #[test]
    fn panel_tabs_are_compact_single_line_vscode_style() {
        let mut demo = WorkbenchDemo::new_with_size(INITIAL_SIZE);
        demo.declarative.runtime_mut().render(INITIAL_SIZE);
        let style = demo
            .declarative
            .runtime()
            .scene()
            .with_widget(demo.ids.panel_tabs, |widget| {
                *widget
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap()
                    .tabs()
                    .style()
            })
            .unwrap();
        assert_eq!(style.tab_bar_height, 35.0);
        assert_eq!(style.tab_vertical_inset, 4.0);
        assert_eq!(style.tab_min_width, 0.0);
        assert_ne!(style.active_tab_color, style.inactive_tab_color);
    }

    #[test]
    fn workspace_search_click_focuses_real_quick_access_input() {
        let mut demo = WorkbenchDemo::new_with_size(INITIAL_SIZE);
        demo.declarative.runtime_mut().render(INITIAL_SIZE);
        let (position, input_id) = demo
            .declarative
            .runtime()
            .scene()
            .with_widget(demo.ids.workspace_search, |widget| {
                let input = widget.as_any().downcast_ref::<AutoComplete>().unwrap();
                (
                    (widget.bounds().min + widget.bounds().max) * 0.5,
                    input.input_id(),
                )
            })
            .unwrap();

        demo.declarative.runtime_mut().scene_mut().update(
            INITIAL_SIZE,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        demo.declarative.runtime_mut().scene_mut().update(
            INITIAL_SIZE,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        assert_eq!(
            demo.declarative.runtime().scene().focused_widget(),
            Some(input_id)
        );
    }

    #[test]
    fn layout_commands_change_the_workbench_state() {
        let mut demo = WorkbenchDemo::new_with_size(INITIAL_SIZE);
        assert!(demo.execute("move-primary"));
        let mut state = None;
        demo.declarative
            .runtime()
            .scene()
            .with_widget(demo.ids.workbench, |widget| {
                state = widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .map(Workbench::snapshot);
            });
        assert_eq!(state.unwrap().primary_side, WorkbenchSide::Right);
    }

    #[test]
    fn hiding_secondary_reflows_editor_and_every_view_group() {
        let mut demo = WorkbenchDemo::new_with_size(INITIAL_SIZE);
        demo.declarative.runtime_mut().render(INITIAL_SIZE);
        let before_editor = demo
            .declarative
            .runtime()
            .scene()
            .with_widget(demo.ids.workbench, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .region_bounds(WorkbenchRegion::Editor)
            })
            .unwrap();

        assert!(demo.execute("toggle-secondary"));
        demo.declarative.runtime_mut().render(INITIAL_SIZE);
        let (editor, secondary) = demo
            .declarative
            .runtime()
            .scene()
            .with_widget(demo.ids.workbench, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                (
                    workbench.region_bounds(WorkbenchRegion::Editor),
                    workbench.region_bounds(WorkbenchRegion::SecondarySideBar),
                )
            })
            .unwrap();
        let (grid_bounds, group_bounds) = demo
            .declarative
            .runtime()
            .scene()
            .with_widget(demo.ids.view_grid, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                (
                    grid.bounds(),
                    ["main", "right", "bottom"].map(|group| grid.group_bounds(group).unwrap()),
                )
            })
            .unwrap();

        assert_eq!(secondary.width(), 0.0);
        assert!(editor.width() > before_editor.width());
        assert_eq!(grid_bounds.max.x, editor.max.x);
        assert!(group_bounds.iter().all(|bounds| {
            bounds.min.x >= grid_bounds.min.x
                && bounds.min.y >= grid_bounds.min.y
                && bounds.max.x <= grid_bounds.max.x
                && bounds.max.y <= grid_bounds.max.y
        }));
    }

    #[test]
    fn visual_qa_preset_combines_primary_and_panel_positions() {
        let mut demo = WorkbenchDemo::new_with_size(INITIAL_SIZE);
        assert!(demo.apply_preset("primary-right-panel-right"));
        let mut state = None;
        demo.declarative
            .runtime()
            .scene()
            .with_widget(demo.ids.workbench, |widget| {
                state = widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .map(Workbench::snapshot);
            });
        let state = state.unwrap();
        assert_eq!(state.primary_side, WorkbenchSide::Right);
        assert_eq!(state.panel_position, WorkbenchPanelPosition::Right);
    }

    #[test]
    fn merged_views_preset_builds_one_container_with_two_vertical_views() {
        let mut demo = WorkbenchDemo::new_with_size(INITIAL_SIZE);
        assert!(demo.apply_preset("merged-views"));
        let (secondary_views, terminal_still_in_panel) = demo
            .declarative
            .runtime()
            .scene()
            .with_widget(demo.ids.workbench, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let secondary = workbench
                    .secondary_side_bar()
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap();
                let panel = workbench
                    .panel()
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap();
                (
                    secondary.view_count("outline"),
                    panel.pages().iter().any(|page| page.key == "terminal"),
                )
            })
            .unwrap();
        assert_eq!(secondary_views, Some(2));
        assert!(!terminal_still_in_panel);
    }

    #[test]
    fn reset_view_layout_restores_group_tree_and_tab_order() {
        let mut demo = WorkbenchDemo::new_with_size(INITIAL_SIZE);
        demo.with_view_grid(|grid| {
            assert!(grid.move_view("activity-rs", "right", 0));
        });
        assert!(demo.execute("reset-view-layout"));
        let restored = demo
            .declarative
            .runtime()
            .scene()
            .with_widget(demo.ids.view_grid, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<WorkbenchViewGrid>()
                    .unwrap()
                    .snapshot()
            })
            .unwrap();
        assert_eq!(restored, demo.initial_view_grid);
    }

    #[test]
    fn second_stage_commands_update_group_split_and_pin_state() {
        let mut demo = WorkbenchDemo::new_with_size(INITIAL_SIZE);
        assert!(demo.execute("maximize-main-group"));
        assert!(demo.execute("toggle-split-axis"));
        assert!(demo.execute("pin-workbench-view"));
        let state = demo
            .declarative
            .runtime()
            .scene()
            .with_widget(demo.ids.view_grid, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                (
                    grid.maximized_group().map(str::to_owned),
                    grid.split_in_group_state("workbench-rs").unwrap(),
                    grid.is_view_pinned("workbench-rs"),
                )
            })
            .unwrap();
        assert_eq!(state.0.as_deref(), Some("main"));
        assert_eq!(state.1.axis, eui_components::ViewSplitAxis::Vertical);
        assert_eq!(state.2, Some(true));
    }

    #[test]
    fn max_main_reflows_one_visible_group_without_destroying_siblings() {
        let mut demo = WorkbenchDemo::new_with_size(INITIAL_SIZE);
        demo.declarative.runtime_mut().render(INITIAL_SIZE);
        assert!(demo.execute("maximize-main-group"));
        demo.declarative.runtime_mut().render(INITIAL_SIZE);

        let (grid_bounds, main, right, bottom, state) = demo
            .declarative
            .runtime()
            .scene()
            .with_widget(demo.ids.view_grid, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                (
                    grid.bounds(),
                    grid.group_bounds("main").unwrap(),
                    grid.group_bounds("right").unwrap(),
                    grid.group_bounds("bottom").unwrap(),
                    grid.snapshot(),
                )
            })
            .unwrap();

        assert_eq!(main, grid_bounds);
        assert_eq!(right.size(), Vec2::ZERO);
        assert_eq!(bottom.size(), Vec2::ZERO);
        assert_eq!(state.maximized_group.as_deref(), Some("main"));
        assert_eq!(state.groups.len(), 3);
    }

    #[test]
    fn example_renders_a_visible_first_frame() {
        let mut demo = WorkbenchDemo::new_with_size(INITIAL_SIZE);
        let mesh = demo.declarative.runtime_mut().render(INITIAL_SIZE);
        assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
    }

    #[test]
    fn light_theme_builds_the_same_workbench_topology() {
        let light = ThemeDefinition::light().resolve().unwrap();
        let demo = WorkbenchDemo::new_with_theme(light);
        let scene = demo.declarative.runtime().scene();
        assert!(has_widget_type::<Workbench>(scene, demo.ids.workbench));
        assert_eq!(scene.theme().palette.canvas, light.palette.canvas);
    }
}
