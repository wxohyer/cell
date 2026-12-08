//! UI 展示应用的反馈浮层、动态布局演示、命令分发、宿主指标与纹理生成。

use super::*;

impl UiShowcase {
    pub(super) fn with_feedback_message_mut<R>(
        &mut self,
        visitor: impl FnOnce(&mut Message) -> R,
    ) -> Option<R> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.feedback_message, |widget| {
                widget.as_any_mut().downcast_mut::<Message>().map(visitor)
            })
            .flatten()
    }

    pub(super) fn show_message(&mut self, text: &str, kind: MessageKind) -> bool {
        self.with_feedback_message_mut(|messages| {
            messages.open(MessageConfig::new(text, kind).closable(true));
        })
        .is_some()
    }

    pub(super) fn with_feedback_overlay_stage_mut<R>(
        &mut self,
        visitor: impl FnOnce(&mut FeedbackOverlayStage) -> R,
    ) -> Option<R> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.feedback_overlay_stage, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<FeedbackOverlayStage>()
                    .map(visitor)
            })
            .flatten()
    }

    pub(super) fn with_showcase_drawer_mut<R>(&mut self, visitor: impl FnOnce(&mut Drawer) -> R) -> Option<R> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.showcase_drawer, |widget| {
                widget.as_any_mut().downcast_mut::<Drawer>().map(visitor)
            })
            .flatten()
    }

    pub(super) fn open_showcase_drawer(&mut self, placement: DrawerPlacement) -> bool {
        let changed = self
            .with_showcase_drawer_mut(|drawer| {
                drawer.set_placement(placement);
                let _ = drawer.set_open(true);
            })
            .is_some();
        if changed {
            self.set_status(format!(
                "Drawer::Opened · {placement:?} · 遮罩 / Esc / 关闭按钮可用"
            ));
        }
        changed
    }

    pub(super) fn with_dynamic_wrap_preview_mut<R>(
        &mut self,
        visitor: impl FnOnce(&mut WrapBox) -> R,
    ) -> Option<R> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.dynamic_wrap_preview, |widget| {
                widget.as_any_mut().downcast_mut::<WrapBox>().map(visitor)
            })
            .flatten()
    }

    pub(super) fn with_floating_window_stage_mut<R>(
        &mut self,
        visitor: impl FnOnce(&mut FloatingWindowStage) -> R,
    ) -> Option<R> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.floating_window_stage, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<FloatingWindowStage>()
                    .map(visitor)
            })
            .flatten()
    }

    pub(super) fn publish_layout_item_count(&mut self, count: usize) {
        self.set_model_text("layout.item-count", format!("{count} items"));
    }

    pub(super) fn show_breadcrumb_activation(&mut self, source: WidgetId, value: &UiActionValue) -> bool {
        let is_breadcrumb = self
            .declarative
            .runtime()
            .scene()
            .with_widget(source, |widget| widget.as_any().is::<eui::Breadcrumb>())
            .unwrap_or(false);
        if !is_breadcrumb {
            return false;
        }
        let UiActionValue::Selection { key: Some(key), .. } = value else {
            return false;
        };
        let status = format!("Breadcrumb::Activated · key = {key:?}");
        self.set_model_text("breadcrumb.status", status.clone());
        self.set_status(status);
        true
    }

    pub(super) fn update_tooltip_demo(&mut self, clear_title: bool) -> bool {
        let Some(id) = self.declarative.output().id("tooltip-demo-host") else {
            return false;
        };
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |widget| {
                let tooltip = widget
                    .as_any_mut()
                    .downcast_mut::<eui::Tooltip>()
                    .expect("Tooltip demo");
                if clear_title {
                    let title = if tooltip.title().is_empty() {
                        "宿主静默控制 open，切换主题保留状态。"
                    } else {
                        ""
                    };
                    tooltip.set_title(title);
                } else {
                    tooltip.set_open(!tooltip.is_open());
                }
            });
        true
    }

    pub(super) fn update_descriptions_demo(&mut self, command: &str) -> bool {
        if command == "descriptions-narrow" || command == "descriptions-wide" {
            let id = self
                .declarative
                .output()
                .id("descriptions-demo-width")
                .expect("Descriptions SizeBox");
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::SizeBox>()
                        .expect("SizeBox")
                        .set_width(Some(if command == "descriptions-narrow" {
                            360.0
                        } else {
                            780.0
                        }));
                });
        } else if command == "descriptions-extra" || command == "descriptions-content" {
            self.set_model_text(
                "descriptions.events",
                format!("{} · 真实子控件 Activated；未执行作品编辑", command),
            );
        } else {
            let id = self
                .declarative
                .output()
                .id("descriptions-demo-main")
                .expect("Descriptions demo");
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |widget| {
                    let details = widget
                        .as_any_mut()
                        .downcast_mut::<eui::Descriptions>()
                        .expect("Descriptions");
                    match command {
                        "descriptions-large" => details.set_size(eui::DescriptionSize::Large),
                        "descriptions-medium" => details.set_size(eui::DescriptionSize::Medium),
                        "descriptions-small" => details.set_size(eui::DescriptionSize::Small),
                        "descriptions-border" => details.set_bordered(!details.is_bordered()),
                        "descriptions-colon" => details.set_colon(!details.colon()),
                        "descriptions-layout" => details.set_layout(
                            if details.layout_kind() == eui::DescriptionLayout::Horizontal {
                                eui::DescriptionLayout::Vertical
                            } else {
                                eui::DescriptionLayout::Horizontal
                            },
                        ),
                        _ => {}
                    }
                });
        }
        true
    }

    pub(super) fn execute(&mut self, command: &str) -> bool {
        match command {
            command if command.starts_with("descriptions-") => {
                self.update_descriptions_demo(command)
            }
            "tooltip-toggle-open" => self.update_tooltip_demo(false),
            "tooltip-toggle-title" => self.update_tooltip_demo(true),
            "toggle-console" => self.toggle_console(),
            "nav-overview" => self.navigate(0, "Overview"),
            "nav-foundations" => self.navigate(1, "Foundations"),
            "nav-general" => self.navigate(2, "General"),
            "nav-navigation" => self.navigate(3, "Navigation"),
            "nav-data-entry" => self.navigate(4, "Data Entry"),
            "nav-data-display" => self.navigate(5, "Data Display"),
            "nav-feedback" => self.navigate(6, "Feedback & Overlay"),
            "nav-layout" => self.navigate(7, "Layout & Container"),
            "nav-composites" => self.navigate(8, "eui_components"),
            "nav-diagnostics" => self.navigate(9, "Diagnostics"),
            "nav-icons" => self.navigate(10, "图标资源"),
            "nav-vectors" => self.navigate(11, "二维图形"),
            "nav-slot-layout" => self.navigate(12, "Slot · 自适应布局"),
            "nav-formulas" => self.navigate(13, "数学公式"),
            "nav-plots" => self.navigate(14, "函数绘图"),
            "nav-border-beam" => self.navigate(15, "边框流光"),
            "button-primary" => {
                self.set_status("Button::Clicked · General / Primary");
                true
            }
            "message-info" => {
                let changed = self.show_message("Info · 组件信息已更新", MessageKind::Info);
                self.set_status("Message::Info 已触发");
                changed
            }
            "message-success" => {
                let changed = self.show_message("Success · 自动化检查通过", MessageKind::Success);
                self.set_status("Message::Success 已触发");
                changed
            }
            "message-warning" => {
                let changed =
                    self.show_message("Warning · Web 视觉验收待完成", MessageKind::Warning);
                self.set_status("Message::Warning 已触发");
                changed
            }
            "message-error" => {
                let changed = self.show_message("Error · 示例错误状态", MessageKind::Error);
                self.set_status("Message::Error 已触发");
                changed
            }
            "feedback-open-popover" => {
                let changed = self
                    .with_feedback_overlay_stage_mut(|stage| {
                        stage.show_popover();
                        true
                    })
                    .unwrap_or(false);
                self.set_status("Popover::Opened · 点击浮层外关闭");
                changed
            }
            "feedback-open-popconfirm" => {
                let changed = self
                    .with_feedback_overlay_stage_mut(|stage| {
                        stage.show_popconfirm();
                        true
                    })
                    .unwrap_or(false);
                self.set_status("Popconfirm::Opened · 请选择确认或取消");
                changed
            }
            "feedback-open-modal" => {
                let changed = self
                    .with_feedback_overlay_stage_mut(|stage| {
                        stage.show_modal();
                        true
                    })
                    .unwrap_or(false);
                self.set_status("Modal::Opened · 背景交互已屏蔽");
                changed
            }
            "drawer-left" => self.open_showcase_drawer(DrawerPlacement::Left),
            "drawer-right" => self.open_showcase_drawer(DrawerPlacement::Right),
            "drawer-top" => self.open_showcase_drawer(DrawerPlacement::Top),
            "drawer-bottom" => self.open_showcase_drawer(DrawerPlacement::Bottom),
            "drawer-close" => {
                let changed = self
                    .with_showcase_drawer_mut(|drawer| drawer.set_open(false).is_some())
                    .unwrap_or(false);
                self.set_status("Drawer::Closed · Content action");
                changed
            }
            "slot-scene-click" => {
                self.set_status("工具层空白穿透 · 场景内容收到点击");
                true
            }
            "layout-add-item" => {
                self.layout_item_serial += 1;
                let serial = self.layout_item_serial;
                let count = self.with_dynamic_wrap_preview_mut(|wrap| {
                    wrap.push(dynamic_chip(serial));
                    wrap.children().len()
                });
                if let Some(count) = count {
                    self.publish_layout_item_count(count);
                    self.set_status(format!("WrapBox::Added · Item {serial:02}"));
                    true
                } else {
                    false
                }
            }
            "layout-remove-item" => {
                let count = self
                    .with_dynamic_wrap_preview_mut(|wrap| {
                        wrap.pop()?;
                        Some(wrap.children().len())
                    })
                    .flatten();
                if let Some(count) = count {
                    self.publish_layout_item_count(count);
                    self.set_status("WrapBox::Removed · 已重新流式布局");
                    true
                } else {
                    self.set_status("WrapBox 已为空 · 没有可删除的子项");
                    true
                }
            }
            "layout-toggle-spacing" => {
                self.layout_compact_spacing = !self.layout_compact_spacing;
                let compact = self.layout_compact_spacing;
                let changed = self
                    .with_dynamic_wrap_preview_mut(|wrap| {
                        wrap.set_spacing(Vec2::splat(if compact { 4.0 } else { 14.0 }));
                        true
                    })
                    .unwrap_or(false);
                self.set_status(if compact {
                    "WrapBox::Spacing · Compact 4 px"
                } else {
                    "WrapBox::Spacing · Comfortable 14 px"
                });
                changed
            }
            "layout-reset-items" => {
                let changed = self
                    .with_dynamic_wrap_preview_mut(|wrap| {
                        wrap.clear();
                        for index in 1..=6 {
                            wrap.push(dynamic_chip(index));
                        }
                        wrap.set_spacing(Vec2::splat(8.0));
                        true
                    })
                    .unwrap_or(false);
                self.layout_item_serial = 6;
                self.layout_compact_spacing = false;
                self.publish_layout_item_count(6);
                self.set_status("WrapBox::Reset · 6 items / 8 px spacing");
                changed
            }
            "layout-open-window" => {
                let changed = self
                    .with_floating_window_stage_mut(|stage| {
                        stage.open_window();
                        true
                    })
                    .unwrap_or(false);
                self.set_status("Window::Opened · 可拖动、缩放、折叠和关闭");
                changed
            }
            _ => {
                crate::plot_lab::execute(&mut self.declarative, command)
                    || crate::formula_lab::execute(&mut self.declarative, command)
            }
        }
    }

    pub(super) fn publish_host_metrics(&mut self, stats: HostFrameStats) {
        let frame_interval_ms = stats.frame_interval_ms.max(0.0);
        let fps = if frame_interval_ms > 0.0 {
            1_000.0 / frame_interval_ms
        } else {
            0.0
        };
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.ids.live_stat_overlay, |widget| {
                if let Some(overlay) = widget.as_any_mut().downcast_mut::<StatOverlay>() {
                    overlay.set_stats(
                        ActiveStatGroups {
                            fps: true,
                            drawcalls: true,
                        },
                        StatSnapshot {
                            fps,
                            frame_interval_ms,
                            cpu_frame_ms: stats.cpu_frame_ms,
                            ui_draw_calls: stats.ui.draw_calls,
                            ui_vertices: stats.ui.vertices,
                            ui_indices: stats.ui.indices,
                            ui_primitive_ranges: stats.ui.primitive_ranges,
                            ui_submitted_triangles: stats.ui.submitted_triangles,
                        },
                    );
                }
            });
    }
}

pub(super) fn frame_skin_pixels() -> Vec<u8> {
    let mut pixels = vec![0; 16 * 16 * 4];
    for y in 0..16 {
        for x in 0..16 {
            let outside_x = !(4..12).contains(&x);
            let outside_y = !(4..12).contains(&y);
            let edge = outside_x || outside_y;
            let corner = outside_x && outside_y;
            let color = if corner {
                [63, 178, 255, 255]
            } else if edge {
                [48, 68, 88, 255]
            } else {
                [25, 34, 44, 255]
            };
            let index = (y * 16 + x) * 4;
            pixels[index..index + 4].copy_from_slice(&color);
        }
    }
    pixels
}

pub(super) fn sdf_frame_pixels(distance_range: f32) -> Vec<u8> {
    let mut pixels = vec![0; 32 * 32 * 4];
    let center = 15.5;
    let half = 11.5;
    let radius = 6.0;
    for y in 0..32 {
        for x in 0..32 {
            let px = (x as f32 - center).abs() - (half - radius);
            let py = (y as f32 - center).abs() - (half - radius);
            let outside_x = px.max(0.0);
            let outside_y = py.max(0.0);
            let distance = (outside_x * outside_x + outside_y * outside_y).sqrt()
                + px.max(py).min(0.0)
                - radius;
            let encoded = (0.5 + distance / (2.0 * distance_range)).clamp(0.0, 1.0);
            let index = (y * 32 + x) * 4;
            pixels[index] = 0;
            pixels[index + 1] = 0;
            pixels[index + 2] = 0;
            pixels[index + 3] = (encoded * 255.0).round() as u8;
        }
    }
    pixels
}

impl Default for UiShowcase {
    fn default() -> Self {
        Self::new()
    }
}
