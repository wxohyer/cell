//! UI 展示应用的外观切换、下拉菜单、控制台抽屉与页面导航搜索逻辑。

use super::*;

impl UiShowcase {
    pub(super) fn appearance_label(&self) -> String {
        format!("{:?} / {:?}", self.theme_mode, self.density)
    }

    pub(super) fn sync_appearance_controls(&mut self) {
        let selected = usize::from(self.theme_mode == ThemeMode::Light);
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.theme_selector,
            |widget| {
                let control = widget
                    .as_any_mut()
                    .downcast_mut::<SegmentedControl>()
                    .expect("theme-selector must remain a SegmentedControl");
                if let Some(segment) = control.segments().get(selected) {
                    control.set_selected(segment.id);
                }
            },
        );
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.density_dropdown,
            |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Dropdown>()
                    .expect("density-dropdown must remain a Dropdown")
                    .set_label(match self.density {
                        ThemeDensity::Compact => "Compact",
                        ThemeDensity::Comfortable => "Comfortable",
                    });
            },
        );
        self.set_model_text("runtime.appearance", self.appearance_label());
    }

    pub(super) fn set_appearance(&mut self, mode: ThemeMode, density: ThemeDensity) -> bool {
        if self.theme_mode == mode && self.density == density {
            return false;
        }
        let theme = match mode {
            ThemeMode::Dark => ThemeDefinition::dark(),
            ThemeMode::Light => ThemeDefinition::light(),
        }
        .with_density(density)
        .with_reduced_motion(self.declarative.theme().motion.reduced_motion)
        .resolve()
        .expect("valid showcase theme");
        self.declarative
            .set_theme(theme)
            .expect("validated showcase style tokens");
        self.theme_mode = mode;
        self.density = density;
        self.sync_appearance_controls();
        self.set_status(format!("Theme::Changed · {}", self.appearance_label()));
        true
    }

    pub(super) fn set_model_text(&mut self, path: &str, value: impl Into<String>) {
        let value = UiValue::Text(value.into());
        if self.declarative.view_model().get(path) == Some(&value) {
            return;
        }
        self.declarative
            .view_model_mut()
            .insert(path.to_owned(), value);
        self.pending_model_sync = true;
    }

    pub(super) fn show_dropdown_activation(&mut self, source: WidgetId, key: &str) -> bool {
        let mut changed = false;
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(source, |widget| {
                let Some(dropdown) = widget.as_any_mut().downcast_mut::<Dropdown>() else {
                    return;
                };
                let Some(label) = dropdown.item_label(key).map(str::to_owned) else {
                    return;
                };
                if dropdown.label() != label {
                    dropdown.set_label(label);
                    changed = true;
                }
            });
        changed
    }

    pub(super) fn set_status(&mut self, message: impl Into<String>) {
        self.set_model_text("status.text", message);
    }

    pub(super) fn with_console_drawer_mut<R>(
        &mut self,
        visitor: impl FnOnce(&mut ConsoleDrawer) -> R,
    ) -> Option<R> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.console_drawer, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ConsoleDrawer>()
                    .map(visitor)
            })
            .flatten()
    }

    pub(super) fn console_open(&self) -> bool {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.console_drawer, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ConsoleDrawer>()
                    .is_some_and(ConsoleDrawer::is_open)
            })
            .unwrap_or(false)
    }

    pub(super) fn set_console_open(&mut self, open: bool) -> bool {
        if self.console_open() == open {
            return false;
        }
        if open {
            self.console_restore_focus = self.declarative.runtime().scene().focused_widget();
        }
        self.with_console_drawer_mut(|drawer| drawer.set_open(open));
        if open {
            self.refresh_console_suggestions();
            let focus_id = self
                .declarative
                .runtime()
                .scene()
                .with_widget(self.ids.console_drawer, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ConsoleDrawer>()
                        .map(ConsoleDrawer::command_focus_id)
                })
                .flatten()
                .unwrap_or(self.console_ids.command);
            self.declarative.runtime_mut().focus_widget(focus_id);
            self.set_status("Console::Opened · ` 关闭 · 输入 ui.frame status 查看绘制策略");
        } else {
            if let Some(previous) = self.console_restore_focus.take() {
                self.declarative.runtime_mut().focus_widget(previous);
            }
            self.set_status("Console::Closed · 已恢复之前的焦点");
        }
        true
    }

    pub(super) fn toggle_console(&mut self) -> bool {
        self.set_console_open(!self.console_open())
    }

    pub(super) fn console_command_text(&self) -> String {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.console_drawer, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ConsoleDrawer>()
                    .map(|drawer| drawer.command_text().to_owned())
            })
            .flatten()
            .unwrap_or_default()
    }

    pub(super) fn console_search_text(&self) -> String {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.console_drawer, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ConsoleDrawer>()
                    .map(|drawer| drawer.search_text().to_owned())
            })
            .flatten()
            .unwrap_or_default()
    }

    pub(super) fn sync_console_output(&mut self) -> bool {
        let rows = self
            .console_session
            .output()
            .map(|line| {
                let kind = match line.kind {
                    ConsoleLineKind::Input => LogKind::Command,
                    ConsoleLineKind::Success => LogKind::Success,
                    ConsoleLineKind::Pending => LogKind::Pending,
                    ConsoleLineKind::Error => LogKind::Error,
                    ConsoleLineKind::Event => LogKind::Info,
                };
                LogEntry::new(line.sequence, kind, line.text.clone()).with_progress(line.progress)
            })
            .collect::<Vec<_>>();
        self.with_console_drawer_mut(|drawer| drawer.set_rows(rows))
            .is_some()
    }

    pub(super) fn sync_console_filter(&mut self) -> bool {
        let query = self.console_search_text();
        self.with_console_drawer_mut(|drawer| drawer.set_filter(query, Vec::new()))
            .is_some()
    }

    pub(super) fn refresh_console_suggestions(&mut self) -> bool {
        let query = self.console_command_text().trim().to_ascii_lowercase();
        let suggestions = [
            ("list", "列出全部系统变量与命令"),
            ("help", "列出目录或查看指定条目"),
            ("ui.frame status", "显示当前帧策略"),
            ("ui.frame dirty", "仅在 UI 变脏时重绘"),
            ("ui.frame max", "跟随窗口事件循环尽快重绘"),
            ("ui.frame fixed 30", "固定 30 FPS"),
            ("ui.frame fixed 60", "固定 60 FPS"),
            ("ui.frame fixed 120", "固定 120 FPS"),
            ("clear", "清空 Console 输出"),
        ]
        .into_iter()
        .filter(|(command, _)| !query.is_empty() && command.starts_with(&query))
        .map(|(command, description)| {
            CommandSuggestion::from_value(command).with_secondary(description)
        })
        .collect();
        self.with_console_drawer_mut(|drawer| drawer.set_command_suggestions(suggestions))
            .is_some()
    }

    pub(super) fn submit_console(&mut self, line: impl Into<String>) -> bool {
        let line = line.into();
        let line = line.trim();
        if line.is_empty() {
            return false;
        }
        if line.eq_ignore_ascii_case("clear") {
            self.console_session.clear_output();
            self.console_session
                .record_frontend_command("clear", Ok("Console 输出已清空".to_owned()));
        } else {
            self.console_session.submit_local(
                &mut self.control,
                self.console_principal.clone(),
                line.to_owned(),
            );
        }
        self.with_console_drawer_mut(|drawer| drawer.set_command_text(String::new()));
        self.refresh_console_suggestions();
        self.sync_frame_policy_labels();
        self.sync_console_output();
        self.set_status(format!("Console::Executed · {line}"));
        true
    }

    pub(super) fn sync_frame_policy_labels(&mut self) {
        let policy = self.frame_control.policy();
        let label = frame_policy_label(policy);
        self.set_model_text("runtime.frame-policy", label.clone());
        self.with_console_drawer_mut(|drawer| {
            drawer.set_target_label("ui_showcase · local");
            drawer.set_policy_label(label);
        });
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.ids.live_stat_overlay, |widget| {
                if let Some(overlay) = widget.as_any_mut().downcast_mut::<StatOverlay>() {
                    overlay.set_rate_label(if policy == FramePolicy::Dirty {
                        "Redraw Hz"
                    } else {
                        "FPS"
                    });
                }
            });
    }

    pub(super) fn navigate(&mut self, page: usize, label: &str) -> bool {
        let page_id = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.page_tabs, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TabView>()
                    .and_then(|tabs| tabs.pages().get(page))
                    .map(|page| page.id())
            })
            .flatten();
        let Some(page_id) = page_id else {
            return false;
        };
        let changed = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.page_tabs, |widget| {
                let Some(tabs) = widget.as_any_mut().downcast_mut::<TabView>() else {
                    return false;
                };
                tabs.set_active(page_id);
                true
            })
            .unwrap_or(false);
        if !changed {
            return false;
        }
        let sidebar_group = match page {
            0 | 1 => Some("library"),
            2..=7 | 12 | 15 => Some("components"),
            8 => Some("composites"),
            _ => None,
        };
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.sidebar_navigation,
            |widget| {
                if let Some(collapse) = widget.as_any_mut().downcast_mut::<Collapse>() {
                    collapse.set_active_keys(sidebar_group);
                }
            },
        );
        self.set_status(format!(
            "已打开 {label} · {PLATFORM_LABEL} / {}",
            self.appearance_label()
        ));
        true
    }

    pub(super) fn sync_search_route(&mut self) -> bool {
        let query = self
            .declarative
            .view_model()
            .get("filters.query")
            .and_then(|value| match value {
                UiValue::Text(value) => Some(value.trim().to_lowercase()),
                UiValue::Number(_) | UiValue::Bool(_) | UiValue::Range { .. } => None,
            })
            .unwrap_or_default();
        if query == self.last_search_query {
            return false;
        }
        self.last_search_query.clone_from(&query);
        if query.is_empty() {
            self.set_status("搜索已清除 · Overview 保持当前页面");
            return true;
        }

        if let Some((page, label)) = search_route(&query) {
            self.navigate(page, label)
        } else {
            self.set_status(format!("未找到组件 · {query}"));
            true
        }
    }
}
