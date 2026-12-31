use eui::{EventState, Renderer, WidgetExt, WidgetUpdate};
use math::Color32;

use super::types::splitter_handle_centers;
use super::*;

impl Workbench {
    pub fn exclusive_layout_controls(&self) -> Option<[bool; 2]> {
        self.title_bar.exclusive_controls()
    }

    /// While an exclusive body is active, the two trailing controls report toggle
    /// requests for its panel and secondary sidebar without mutating the layout.
    /// Their projected visibility is ordered as [panel, secondary sidebar].
    pub fn set_exclusive_layout_controls(&mut self, controls: Option<[bool; 2]>) -> bool {
        self.layout_dirty |= self.exclusive_layout_controls().is_some() != controls.is_some();
        let changed = self.title_bar.set_exclusive_controls(controls);
        self.dirty |= changed;
        changed
    }

    fn remember_activity_selection(&mut self) {
        self.activity_selection = self
            .activity_bar
            .as_ref()
            .and_then(|widget| widget.as_any().downcast_ref::<ActivityBar>())
            .map(|activity| {
                (
                    activity.active_key().map(str::to_owned),
                    activity.active_target().unwrap_or_default(),
                    activity.sidebar_visible(),
                )
            });
    }

    pub(super) fn prepare_activity_event(&mut self, target: WidgetId) {
        let Some(activity) = self
            .activity_bar
            .as_ref()
            .and_then(|widget| widget.as_any().downcast_ref::<ActivityBar>())
        else {
            return;
        };
        if activity.id() != target || activity.active_target() != Some(ActivityTarget::Panel) {
            return;
        }
        let Some(selected_panel) = self
            .panel
            .as_any()
            .downcast_ref::<SideBarHost>()
            .and_then(SideBarHost::active_key)
        else {
            return;
        };
        if Some(selected_panel) == activity.active_key() {
            return;
        }
        // An independently selected panel has no active activity yet. Clear only the
        // stale highlight before the real activity handles input, so choosing the same
        // old item selects its page instead of emitting a misleading collapse intent.
        self.activity_bar
            .as_mut()
            .unwrap()
            .as_any_mut()
            .downcast_mut::<ActivityBar>()
            .unwrap()
            .set_active_key(None);
        self.remember_activity_selection();
    }

    pub(super) fn sync_changed_activity_selection(&mut self) -> bool {
        let changed = self
            .activity_bar
            .as_ref()
            .and_then(|widget| widget.as_any().downcast_ref::<ActivityBar>())
            .is_some_and(|activity| {
                self.activity_selection.as_ref().is_none_or(|old| {
                    old.0.as_deref() != activity.active_key()
                        || old.1 != activity.active_target().unwrap_or_default()
                        || old.2 != activity.sidebar_visible()
                })
            });
        changed && self.sync_layout_from_activity()
    }

    pub(super) fn sync_activity_from_layout(&mut self) {
        // Layout visibility is not a new activity choice. Propagate a changed key
        // before acknowledging it, but do not replay an unchanged key over a tab.
        let pending_choice = self
            .activity_bar
            .as_ref()
            .and_then(|widget| widget.as_any().downcast_ref::<ActivityBar>())
            .is_some_and(|activity| {
                self.activity_selection.as_ref().is_none_or(|old| {
                    old.0.as_deref() != activity.active_key()
                        || old.1 != activity.active_target().unwrap_or_default()
                })
            });
        if let Some(activity) = self
            .activity_bar
            .as_mut()
            .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
        {
            let visible = match activity.active_target() {
                Some(ActivityTarget::Panel) => self.layout_state.panel_visible,
                Some(ActivityTarget::PrimarySideBar) | None => {
                    self.layout_state.primary_side_bar_visible
                }
            };
            activity.set_sidebar_visible(visible);
        }
        if pending_choice {
            self.sync_layout_from_activity();
        } else {
            self.remember_activity_selection();
        }
    }

    pub(super) fn sync_panel_activity_from_layout(&mut self) {
        let panel_key = self
            .panel
            .as_any()
            .downcast_ref::<SideBarHost>()
            .and_then(SideBarHost::active_key)
            .map(str::to_owned);
        let mut matched_panel_activity = false;
        if let Some(activity) = self
            .activity_bar
            .as_mut()
            .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
            && let Some(panel_key) = panel_key
            && activity.items().iter().any(|item| {
                item.key == panel_key && item.target == ActivityTarget::Panel && item.visible
            })
        {
            activity.set_active_key(Some(&panel_key));
            activity.set_sidebar_visible(self.layout_state.panel_visible);
            matched_panel_activity = true;
        }
        if !matched_panel_activity {
            self.sync_activity_from_layout();
        }
        self.remember_activity_selection();
    }

    pub(super) fn sync_bars_from_layout(&mut self) {
        let primary_edge = match self.layout_state.primary_side {
            WorkbenchSide::Left => WorkbenchBarEdge::Left,
            WorkbenchSide::Right => WorkbenchBarEdge::Right,
        };
        let secondary_edge = match self.layout_state.primary_side.opposite() {
            WorkbenchSide::Left => WorkbenchBarEdge::Left,
            WorkbenchSide::Right => WorkbenchBarEdge::Right,
        };
        let panel_edge = match self.layout_state.panel_position {
            WorkbenchPanelPosition::Bottom => WorkbenchBarEdge::Bottom,
            WorkbenchPanelPosition::Left => WorkbenchBarEdge::Left,
            WorkbenchPanelPosition::Right => WorkbenchBarEdge::Right,
        };
        self.title_bar.set_presentation(
            &self.chrome.command_center_text,
            [
                WorkbenchTitleBarControl {
                    edge: primary_edge,
                    visible: self.layout_state.primary_side_bar_visible,
                },
                WorkbenchTitleBarControl {
                    edge: panel_edge,
                    visible: self.layout_state.panel_visible,
                },
                WorkbenchTitleBarControl {
                    edge: secondary_edge,
                    visible: self.layout_state.secondary_side_bar_visible,
                },
            ],
            self.layout_state.layout_controls_visible,
            WorkbenchTitleBarStyle {
                background: self.style.title_background,
                text: self.style.text,
                muted: self.style.muted_text,
                border: self.style.border,
                command_background: self.style.command_center_background,
                control_hover_background: self.style.layout_control_hover_background,
                control_icon: self.style.layout_control_icon,
                leading_inset: self.style.title_bar_leading_inset,
                activity_bar_width: self.style.activity_bar_width,
                control_width: self.style.layout_control_width,
                control_gap: self.style.layout_control_gap,
                control_inset: self.style.layout_control_inset,
                control_corner_radius: self.style.layout_control_corner_radius,
            },
        );
        self.sync_status_bar_presentation();
    }

    pub(super) fn sync_status_bar_presentation(&mut self) {
        self.bottom_bar.set_presentation(
            &self.chrome.status_left,
            &self.chrome.status_right,
            WorkbenchBottomBarStyle {
                background: self.style.status_background,
                text: self.style.muted_text,
            },
        );
    }

    pub(super) fn sync_hosts_from_layout(&mut self) {
        let primary_visible = self.layout_state.primary_side_bar_visible;
        let secondary_visible = self.layout_state.secondary_side_bar_visible;
        let panel_visible = self.layout_state.panel_visible;
        if let Some(host) = self
            .primary_side_bar
            .as_any_mut()
            .downcast_mut::<SideBarHost>()
        {
            host.set_visible(primary_visible);
            host.set_view_axis(SideBarViewAxis::Vertical);
        }
        if let Some(host) = self
            .secondary_side_bar
            .as_any_mut()
            .downcast_mut::<SideBarHost>()
        {
            host.set_visible(secondary_visible);
            host.set_maximized(self.layout_state.secondary_side_bar_maximized);
            host.set_view_axis(SideBarViewAxis::Vertical);
        }
        if let Some(host) = self.panel.as_any_mut().downcast_mut::<SideBarHost>() {
            host.set_visible(panel_visible);
            host.set_view_axis(
                if self.layout_state.panel_position == WorkbenchPanelPosition::Bottom {
                    SideBarViewAxis::Horizontal
                } else {
                    SideBarViewAxis::Vertical
                },
            );
        }
    }

    pub(super) fn sync_layout_from_activity(&mut self) -> bool {
        let Some(activity) = self
            .activity_bar
            .as_ref()
            .and_then(|widget| widget.as_any().downcast_ref::<ActivityBar>())
        else {
            return false;
        };
        let active_key = activity.active_key().map(str::to_owned);
        let active_target = activity.active_target().unwrap_or_default();
        let visible = activity.sidebar_visible();
        let changed = match active_target {
            ActivityTarget::PrimarySideBar => {
                let mut changed = self.layout_state.primary_side_bar_visible != visible;
                self.layout_state.primary_side_bar_visible = visible;
                if let Some(sidebar) = self
                    .primary_side_bar
                    .as_any_mut()
                    .downcast_mut::<SideBarHost>()
                {
                    changed |= sidebar.is_visible() != visible;
                    sidebar.set_visible(visible);
                    if let Some(key) = active_key {
                        changed |= sidebar.active_key() != Some(key.as_str());
                        sidebar.set_active_key(&key);
                    }
                }
                changed
            }
            ActivityTarget::Panel => {
                let mut changed = self.layout_state.panel_visible != visible;
                self.layout_state.panel_visible = visible;
                if let Some(panel) = self.panel.as_any_mut().downcast_mut::<SideBarHost>() {
                    changed |= panel.is_visible() != visible;
                    panel.set_visible(visible);
                    if let Some(key) = active_key {
                        changed |= panel.active_key() != Some(key.as_str());
                        panel.set_active_key(&key);
                    }
                }
                changed
            }
        };
        if changed {
            self.dirty = true;
            self.layout_dirty = true;
        }
        self.remember_activity_selection();
        changed
    }

    pub(super) fn update_layout_controls(&mut self, interaction: EventState) -> WidgetUpdate {
        let mut output = WidgetUpdate::default();
        let control_clicked = self.title_bar.update_controls(&interaction);
        let command_clicked = self.title_bar.update_command_center(&interaction);
        if self.title_bar.has_hovered_control() || self.title_bar.has_hovered_command_center() {
            output.cursor_icon = Some(CursorIcon::Pointer);
        }
        if self.title_bar.is_dirty() {
            self.dirty = true;
        }
        if command_clicked {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::Activated)
                    .with_value(UiActionValue::Text("command-center".into())),
            );
            self.dirty = true;
        }
        if let Some(index) = control_clicked {
            if self.exclusive_layout_controls().is_some() {
                let key = match index {
                    1 => "exclusive-panel",
                    2 => "exclusive-secondary-side-bar",
                    _ => unreachable!("exclusive layout control index"),
                };
                output.actions.push(
                    UiAction::new(self.id, UiActionKind::ViewChanged)
                        .with_value(UiActionValue::Text(key.into())),
                );
                self.dirty = true;
                return output;
            }
            let (key, visible) = match index {
                0 => {
                    self.toggle_primary_side_bar();
                    (
                        "primary-side-bar",
                        self.layout_state.primary_side_bar_visible,
                    )
                }
                1 => {
                    self.toggle_panel();
                    ("panel", self.layout_state.panel_visible)
                }
                2 => {
                    self.toggle_secondary_side_bar();
                    (
                        "secondary-side-bar",
                        self.layout_state.secondary_side_bar_visible,
                    )
                }
                _ => unreachable!("layout control index"),
            };
            output.layout_requested = true;
            output.actions.push(
                UiAction::new(self.id, UiActionKind::ViewChanged)
                    .with_value(UiActionValue::Text(format!("{key}:{visible}"))),
            );
            self.dirty = true;
            self.layout_dirty = true;
        }
        output
    }

    pub(super) fn render_splitter_handle(
        &self,
        renderer: &mut Renderer,
        splitter: &WorkbenchSplitter,
        color: Color32,
    ) {
        for center in splitter_handle_centers(splitter.visual, splitter.cursor) {
            renderer.draw_rect(
                Rect::from_center_size(center, Vec2::splat(2.0)),
                Some(color),
                None,
            );
        }
    }
}
