//! UiShowcase 的 EuiApplication 运行时实现、默认视图模型与搜索路由表。

use super::*;

impl EuiApplication for UiShowcase {
    fn init() -> Self {
        let mut showcase = Self::new();
        if let Ok(page) = std::env::var("UI_SHOWCASE_PAGE") {
            let route = match page.trim().to_ascii_lowercase().as_str() {
                "overview" => Some((0, "Overview")),
                "foundations" => Some((1, "Foundations")),
                "general" => Some((2, "General")),
                "navigation" => Some((3, "Navigation")),
                "data-entry" => Some((4, "Data Entry")),
                "data-display" | "descriptions" => Some((5, "Data Display")),
                "feedback" | "progress" | "tooltip" => Some((6, "Feedback & Overlay")),
                "layout" => Some((7, "Layout & Container")),
                "composites" => Some((8, "eui_components")),
                "diagnostics" => Some((9, "Diagnostics")),
                "icons" => Some((10, "图标资源")),
                "vectors" => Some((11, "二维图形")),
                "slot-layout" => Some((12, "Slot · 自适应布局")),
                "formulas" => Some((13, "数学公式")),
                "plots" => Some((14, "函数绘图")),
                "border-beam" | "borderbeam" => Some((15, "边框流光")),
                _ => None,
            };
            if let Some((index, label)) = route {
                showcase.navigate(index, label);
            }
        }
        showcase
    }

    fn runtime(&self) -> &UiRuntime {
        self.declarative.runtime()
    }

    fn take_clipboard_text(&mut self) -> Option<String> {
        self.icon_clipboard.take()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.declarative.runtime_mut()
    }

    fn input_config() -> InputConfig {
        InputConfig::from_ron_str(
            r#"(
                schema_id: "cell.input_config",
                schema_version: 1,
                contexts: [(
                    name: "showcase-console",
                    priority: 1000,
                    enabled: true,
                    actions: [
                        (name: "toggle-console", consume: true, bindings: [(type: "keyboard", key: "Backquote")]),
                    ],
                )],
            )"#,
        )
        .expect("showcase console input config must remain valid")
    }

    fn process_input(&mut self, input: &InputFrame, _size: Vec2) {
        if input.just_triggered("toggle-console") {
            self.toggle_console();
        } else if self.console_open() && input.ui().cancel_requested() {
            self.set_console_open(false);
        }
    }

    fn needs_continuous_redraw(&self) -> bool {
        self.button_demo.is_running()
    }

    fn frame_policy(&self) -> FramePolicy {
        self.frame_control.policy()
    }

    fn observe_host_frame(&mut self, stats: HostFrameStats) {
        let vector = stats.ui.vector;
        let values = [
            vector.vector_preparations,
            vector.geometry_upload_bytes,
            vector.vector_bytes,
            vector.raster_bytes,
            vector.geometry_bytes,
            vector.msaa_bytes,
        ];
        // Do not visit or invalidate the lab on stable observations. In particular,
        // cache_hits must not turn a diagnostics repaint into another repaint.
        if self.last_vector_gpu != values {
            self.last_vector_gpu = values;
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.ids.vector_lab, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<crate::vector_lab::VectorLab>()
                        .expect("vector lab")
                        .set_gpu_stats(values);
                });
        }
        if stats.frame_interval_ms.is_finite() && stats.frame_interval_ms > 0.0 {
            self.metric_elapsed_ms += stats.frame_interval_ms;
            self.metric_cpu_total_ms += stats.cpu_frame_ms.max(0.0);
            self.metric_sample_count += 1;
        }
        if self.metric_elapsed_ms >= METRIC_REFRESH_MS {
            let sample_count = f64::from(self.metric_sample_count.max(1));
            let averaged = HostFrameStats {
                frame_interval_ms: self.metric_elapsed_ms / sample_count,
                cpu_frame_ms: self.metric_cpu_total_ms / sample_count,
                ui: stats.ui,
                resources: stats.resources,
            };
            self.metric_elapsed_ms = 0.0;
            self.metric_cpu_total_ms = 0.0;
            self.metric_sample_count = 0;
            self.publish_host_metrics(averaged);
        }
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        self.pending_model_sync |= self
            .button_demo
            .advance(&mut self.declarative, input.delta_seconds());
        if self.last_layout_size != Some(size) {
            self.last_layout_size = Some(size);
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(self.ids.root, |widget| {
                    if let Some(root) = widget.as_any_mut().downcast_mut::<eui::SizeBox>() {
                        root.set_width(Some(size.x));
                        root.set_height(Some(size.y));
                    }
                });
        }
        self.declarative
            .runtime_mut()
            .update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let viewport = (
            size.x.round().max(0.0) as u32,
            size.y.round().max(0.0) as u32,
        );
        if self.last_viewport != Some(viewport) {
            self.last_viewport = Some(viewport);
            self.set_model_text(
                "runtime.viewport",
                format!("{} × {}", viewport.0, viewport.1),
            );
        }
        let requested_appearance = frame.actions.iter().find_map(|action| {
            if action.source == self.ids.theme_selector
                && action.kind == UiActionKind::SelectionChanged
                && let UiActionValue::Selection { index, .. } = action.value
            {
                return Some((
                    if index == 0 {
                        ThemeMode::Dark
                    } else {
                        ThemeMode::Light
                    },
                    self.density,
                ));
            }
            if action.source == self.ids.density_dropdown
                && action.kind == UiActionKind::Activated
                && let UiActionValue::Text(key) = &action.value
            {
                let density = match key.as_str() {
                    "compact" => ThemeDensity::Compact,
                    "comfortable" => ThemeDensity::Comfortable,
                    _ => return None,
                };
                return Some((self.theme_mode, density));
            }
            None
        });
        if let Some((mode, density)) = requested_appearance
            && self.set_appearance(mode, density)
        {
            self.last_layout_size = Some(size);
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(self.ids.root, |widget| {
                    if let Some(root) = widget.as_any_mut().downcast_mut::<eui::SizeBox>() {
                        root.set_width(Some(size.x));
                        root.set_height(Some(size.y));
                    }
                });
            crate::formula_lab::sync_status(&mut self.declarative);
            self.declarative.apply_bindings();
            let (base, overlay) = self.declarative.runtime_mut().render_split(size);
            return FrameOutput::with_overlay(base, overlay, true);
        }
        let dpr = self.declarative.runtime().scene().scale_factor();
        let mut icon_changed = false;
        if !frame.actions.is_empty() || self.last_icon_dpr != dpr {
            let mut copied = None;
            let dpr_changed = self.last_icon_dpr != dpr;
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.icon_lab,
                |widget| {
                    let lab = widget
                        .as_any_mut()
                        .downcast_mut::<crate::icon_lab::IconLab>()
                        .expect("icon lab");
                    if dpr_changed {
                        lab.set_dpr(dpr);
                        icon_changed = true;
                    }
                    icon_changed |= lab.handle_actions(&frame.actions);
                    copied = lab.take_copy_text();
                },
            );
            self.last_icon_dpr = dpr;
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.vector_lab,
                |widget| {
                    let lab = widget
                        .as_any_mut()
                        .downcast_mut::<crate::vector_lab::VectorLab>()
                        .expect("vector lab");
                    if dpr_changed {
                        lab.set_dpr(dpr);
                        icon_changed = true;
                    }
                    icon_changed |= lab.handle_actions(&frame.actions);
                },
            );
            if copied.is_some() {
                self.icon_clipboard = copied;
            }
        }
        let bindings_changed = self.declarative.capture_bindings(&frame);
        let navigation_action = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.navigation_native, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<NavigationContextPreview>()
                    .expect("NavigationNative context preview")
                    .handles_actions(&frame.actions)
            })
            .unwrap_or(false);
        let navigation_changed = navigation_action
            && self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(self.ids.navigation_native, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<NavigationContextPreview>()
                        .expect("NavigationNative context preview")
                        .handle_actions(&frame.actions)
                })
                .unwrap_or(false);
        let button_changed = self.button_demo.sync(&mut self.declarative, &frame.actions);
        let segmented_changed = self
            .segmented_demo
            .sync(&mut self.declarative, &frame.actions);
        let splitter_changed = self
            .splitter_demo
            .sync(&mut self.declarative, &frame.actions);
        let switch_changed = self.switch_demo.sync(&mut self.declarative, &frame.actions);
        let border_beam_changed = self
            .border_beam_demo
            .sync(&mut self.declarative, &frame.actions);
        let progress_changed = self
            .progress_demo
            .sync(&mut self.declarative, &frame.actions);
        let text_input_changed = self
            .text_input_demo
            .sync(&mut self.declarative, &frame.actions);
        let time_picker_changed = self
            .time_picker_demo
            .sync(&mut self.declarative, &frame.actions);
        let checkbox_changed = crate::checkbox_demo::sync(&mut self.declarative, &frame.actions);
        let mut changed = bindings_changed
            || navigation_changed
            || button_changed
            || segmented_changed
            || splitter_changed
            || switch_changed
            || progress_changed
            || border_beam_changed
            || checkbox_changed
            || text_input_changed
            || time_picker_changed
            || self.pending_model_sync
            || icon_changed;
        self.pending_model_sync = false;
        if bindings_changed {
            changed |= self.sync_search_route();
        }

        let search_changed = frame.actions.iter().any(|action| {
            action.source == self.console_ids.search && action.kind == UiActionKind::ValueChanged
        });
        if search_changed {
            changed |= self.sync_console_filter();
        }
        let command_changed = frame.actions.iter().any(|action| {
            action.source == self.console_ids.command && action.kind == UiActionKind::ValueChanged
        });
        if command_changed {
            changed |= self.refresh_console_suggestions();
        }
        let command_submitted = frame.actions.iter().find_map(|action| {
            (action.source == self.console_ids.command && action.kind == UiActionKind::Submitted)
                .then(|| match &action.value {
                    UiActionValue::Text(text) => text.clone(),
                    _ => self.console_command_text(),
                })
        });
        if let Some(command) = command_submitted {
            changed |= self.submit_console(command);
        }

        for action in &frame.actions {
            if action.kind == UiActionKind::Activated {
                changed |= self.show_breadcrumb_activation(action.source, &action.value);
            }
            if action.kind == UiActionKind::Activated
                && let Some(command) = self
                    .declarative
                    .command_for(action.source)
                    .map(str::to_owned)
            {
                changed |= self.execute(&command);
            }
            if action.kind == UiActionKind::Activated
                && let UiActionValue::Text(key) = &action.value
            {
                changed |= self.show_dropdown_activation(action.source, key);
            }
        }

        for action in &frame.actions {
            let status = match (&action.kind, &action.value) {
                (
                    UiActionKind::SelectionChanged,
                    UiActionValue::Selection { key: Some(key), .. },
                ) => Some(format!("Selection::Changed · {key:?}")),
                (UiActionKind::SelectionChanged, UiActionValue::Item { key: Some(key), .. }) => {
                    Some(format!("Item::Selected · {key}"))
                }
                (
                    UiActionKind::ValueChanged,
                    UiActionValue::Time {
                        hour,
                        minute,
                        second,
                    },
                ) => Some(format!(
                    "TimePicker::Changed · {hour:02}:{minute:02}:{second:02}"
                )),
                (UiActionKind::ValueChanged, UiActionValue::Date { year, month, day }) => Some(
                    format!("DatePicker::Changed · {year:04}-{month:02}-{day:02}"),
                ),
                (UiActionKind::Activated, UiActionValue::Message { .. }) => {
                    Some("Message::Clicked".into())
                }
                (UiActionKind::Activated, UiActionValue::Text(key)) => {
                    Some(format!("Dropdown::Activated · {key}"))
                }
                (UiActionKind::Closed, UiActionValue::Message { reason, .. }) => {
                    Some(format!("Message::Closed · {reason:?}"))
                }
                (UiActionKind::Confirmed, _) => Some("Popconfirm::Confirmed".into()),
                (UiActionKind::Cancelled, _) => Some("Popconfirm::Cancelled".into()),
                (UiActionKind::Dismissed, _) => Some("Overlay::Dismissed · 背景交互恢复".into()),
                (UiActionKind::Closed, UiActionValue::OpenSource(source)) => {
                    Some(format!("Drawer::Closed · {source:?}"))
                }
                (UiActionKind::Closed, UiActionValue::None) => Some("Overlay::Closed".into()),
                (UiActionKind::Collapsed, _) => Some("Widget::Collapsed".into()),
                (UiActionKind::Expanded, _) => Some("Widget::Expanded".into()),
                _ => None,
            };
            if let Some(status) = status {
                self.set_status(status);
                changed = true;
            }
        }

        changed |= self.pending_model_sync;
        self.pending_model_sync = false;
        let mut mesh_changed = changed || frame.mesh_changed;
        let (mut mesh, mut overlay_mesh) = if changed {
            self.declarative.apply_bindings();
            self.declarative.runtime_mut().render_split(size)
        } else {
            (frame.mesh, frame.overlay_mesh)
        };
        if crate::formula_lab::sync_status(&mut self.declarative) {
            self.declarative.apply_bindings();
            (mesh, overlay_mesh) = self.declarative.runtime_mut().render_split(size);
            mesh_changed = true;
        }
        FrameOutput::with_overlay(mesh, overlay_mesh, mesh_changed)
    }
}

pub(super) fn search_route(query: &str) -> Option<(usize, &'static str)> {
    const ROUTES: &[(usize, &str, &[&str])] = &[
        (
            15,
            "边框流光",
            &[
                "border-beam",
                "borderbeam",
                "border beam",
                "边框流光",
                "流光",
            ],
        ),
        (
            14,
            "函数绘图",
            &["plot", "plots", "绘图", "曲线", "sin", "指数"],
        ),
        (
            13,
            "数学公式",
            &["formulas", "formula", "latex", "数学公式", "二次函数"],
        ),
        (10, "图标资源", &["icons", "图标", "图标资源"]),
        (11, "二维图形", &["vectors", "vector", "二维图形", "矢量"]),
        (12, "Slot · 自适应布局", &["slot", "锚点", "自适应布局"]),
        (
            1,
            "Foundations",
            &[
                "foundation",
                "token",
                "typography",
                "spacing",
                "radius",
                "基础",
            ],
        ),
        (
            2,
            "General",
            &[
                "general", "button", "icon", "text", "label", "image", "divider", "通用",
            ],
        ),
        (
            3,
            "Navigation",
            &[
                "navigation",
                "menu",
                "dropdown",
                "tab",
                "segmented",
                "contextmenu",
                "breadcrumb",
                "面包屑",
                "导航",
            ],
        ),
        (
            4,
            "Data Entry",
            &[
                "data entry",
                "input",
                "picker",
                "switch",
                "slider",
                "checkbox",
                "radio",
                "select",
                "color",
                "录入",
            ],
        ),
        (
            5,
            "Data Display",
            &[
                "data display",
                "descriptions",
                "描述列表",
                "badge",
                "list",
                "tree",
                "inspector",
                "details",
                "collapse",
                "展示",
            ],
        ),
        (
            6,
            "Feedback & Overlay",
            &[
                "feedback",
                "tooltip",
                "文字提示",
                "progress",
                "circle",
                "dashboard",
                "进度",
                "overlay",
                "message",
                "modal",
                "popover",
                "popconfirm",
                "drawer",
                "抽屉",
                "反馈",
                "浮层",
            ],
        ),
        (
            7,
            "Layout & Container",
            &[
                "layout",
                "splitter",
                "分隔",
                "分栏",
                "container",
                "canvas",
                "dock",
                "grid",
                "hbox",
                "vbox",
                "panel",
                "sizebox",
                "retainer",
                "wrap",
                "scroll",
                "window",
                "布局",
                "容器",
            ],
        ),
        (
            8,
            "eui_components",
            &[
                "composite",
                "eui_components",
                "logview",
                "statoverlay",
                "workspace",
                "shell",
                "组合",
            ],
        ),
        (
            9,
            "Diagnostics",
            &["diagnostic", "metrics", "acceptance", "诊断", "验收"],
        ),
    ];
    ROUTES.iter().find_map(|(page, label, terms)| {
        terms
            .iter()
            .any(|term| query.contains(term))
            .then_some((*page, *label))
    })
}

pub(super) fn default_view_model() -> BTreeMap<String, UiValue> {
    BTreeMap::from([
        ("filters.query".into(), UiValue::Text(String::new())),
        (
            "descriptions.events".into(),
            UiValue::Text("只读展示 · 等待真实子控件操作".into()),
        ),
        ("radio.value".into(), UiValue::Text("apple".into())),
        (
            "formula.source".into(),
            UiValue::Text(crate::formula_lab::DEFAULT_SOURCE.into()),
        ),
        ("formula.status".into(), UiValue::Text("待排版".into())),
        ("demo.name".into(), UiValue::Text("Print String".into())),
        ("demo.component".into(), UiValue::Text(String::new())),
        ("demo.count".into(), UiValue::Number(42.0)),
        ("demo.time".into(), UiValue::Text("13:30:56".into())),
        ("demo.date".into(), UiValue::Text("2026-08-18".into())),
        (
            "demo.date-selected".into(),
            UiValue::Text("2026-10-24".into()),
        ),
        (
            "demo.date-confirmed".into(),
            UiValue::Text("2026-10-24".into()),
        ),
        (
            "demo.date-formatted".into(),
            UiValue::Text("24/10/2026".into()),
        ),
        ("demo.enabled".into(), UiValue::Bool(true)),
        ("demo.progress".into(), UiValue::Number(62.0)),
        ("progress.value".into(), UiValue::Number(62.0)),
        ("progress.gap-degree".into(), UiValue::Number(90.0)),
        ("progress.gap-placement".into(), UiValue::Text("top".into())),
        ("progress.steps-count".into(), UiValue::Number(5.0)),
        ("progress.steps-gap".into(), UiValue::Number(8.0)),
        (
            "progress.summary".into(),
            UiValue::Text("当前 62% · Slider Change 0 · 按钮赋值 0 · 进度事件 0".into()),
        ),
        (
            "progress.motion".into(),
            UiValue::Text("活动高光：关闭 · 减少动态效果：关闭".into()),
        ),
        ("demo.slider-value".into(), UiValue::Number(35.0)),
        ("demo.color-value".into(), UiValue::Text("#1677FF80".into())),
        (
            "demo.color-gradient".into(),
            UiValue::Text("linear-gradient(90deg, #1677FF 0%, #52C41A 100%)".into()),
        ),
        (
            "demo.slider-range".into(),
            UiValue::Range {
                start: 20.0,
                end: 80.0,
            },
        ),
        ("layout.item-count".into(), UiValue::Text("6 items".into())),
        (
            "runtime.appearance".into(),
            UiValue::Text("Dark / Compact".into()),
        ),
        (
            "runtime.platform".into(),
            UiValue::Text(PLATFORM_LABEL.into()),
        ),
        (
            "runtime.target".into(),
            UiValue::Text(PLATFORM_TARGET.into()),
        ),
        (
            "runtime.viewport".into(),
            UiValue::Text("waiting for host".into()),
        ),
        (
            "runtime.frame-policy".into(),
            UiValue::Text("Fixed 60 FPS".into()),
        ),
        (
            "runtime.font-family".into(),
            UiValue::Text("resolving".into()),
        ),
        (
            "runtime.font-source".into(),
            UiValue::Text("resolving".into()),
        ),
        ("runtime.web-state".into(), UiValue::Text(WEB_STATE.into())),
        (
            "runtime.web-runtime-caption".into(),
            UiValue::Text(WEB_RUNTIME_CAPTION.into()),
        ),
        (
            "breadcrumb.status".into(),
            UiValue::Text("点击祖先项查看稳定 key；末项表示当前位置。".into()),
        ),
        (
            "status.text".into(),
            UiValue::Text(format!(
                "Design implementation · {PLATFORM_LABEL} runtime ready"
            )),
        ),
    ])
    .into_iter()
    .chain(crate::checkbox_demo::initial_model())
    .chain(crate::border_beam_demo::initial_model())
    .chain(crate::button_demo::initial_model())
    .chain(crate::segmented_demo::initial_model())
    .chain(crate::splitter_demo::initial_model())
    .chain(crate::switch_demo::initial_model())
    .chain(crate::text_input_demo::initial_model())
    .chain(crate::time_picker_demo::initial_model())
    .collect()
}

impl ShowcaseIds {
    pub(super) fn from_output(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "UiShowcase".into(),
                message: format!("required id '{name}' is missing"),
            })
        };
        Ok(Self {
            icon_lab: id("icon-lab")?,
            vector_lab: id("vector-lab")?,
            root: id("showcase-root")?,
            theme_selector: id("theme-selector")?,
            navigation_native: id("navigation-native")?,
            density_dropdown: id("density-dropdown")?,
            platform_dropdown: id("platform-dropdown")?,
            sidebar_navigation: id("sidebar-navigation")?,
            page_tabs: id("page-tabs")?,
            feedback_message: id("feedback-message")?,
            feedback_overlay_stage: id("feedback-overlay-stage")?,
            showcase_drawer: id("showcase-drawer")?,
            dynamic_wrap_preview: id("dynamic-wrap-preview")?,
            floating_window_stage: id("floating-window-stage")?,
            live_stat_overlay: id("live-stat-overlay")?,
            console_drawer: id("runtime-console")?,
        })
    }
}

pub(super) fn frame_policy_label(policy: FramePolicy) -> String {
    match policy {
        FramePolicy::Dirty => "Dirty only".to_owned(),
        FramePolicy::Fixed { frames_per_second } => format!("Fixed {frames_per_second} FPS"),
        FramePolicy::Max => "Max FPS".to_owned(),
    }
}
