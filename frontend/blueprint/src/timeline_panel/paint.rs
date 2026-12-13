//! 时间轴曲线画布绘制、关键帧/控制柄渲染与命中测试。

use super::*;

impl BlueprintTimelinePanel {
    pub(super) fn render_panel(&self, r: &mut Renderer) {
        let colors = self.colors;
        let s = self.state.borrow();
        self.painted.set(s.epoch);
        let mut hits = self.hits.borrow_mut();
        hits.clear();

        r.push_clip(self.bounds);
        // 背景
        r.draw_rect(
            self.bounds,
            Some(colors.field(Color32::from_rgb(24, 26, 31))),
            None,
        );

        // 1. 顶部主工具栏
        let tb = self.toolbar_rect();
        r.draw_rect(
            tb,
            Some(colors.surface(Color32::from_rgb(31, 34, 41))),
            None,
        );
        draw_line(
            r,
            Vec2::new(tb.min.x, tb.max.y),
            Vec2::new(tb.max.x, tb.max.y),
            stroke(colors.border(Color32::from_rgb(48, 53, 64)), 1.0),
        );

        let mut x = tb.min.x + 10.0;
        let cy = tb.min.y + 7.0;
        let btn_h = 20.0;
        r.draw_icon(
            &cell_icons::builtin::editor::DELAY,
            Rect::from_min_max(
                Vec2::new(x, tb.min.y + 9.0),
                Vec2::new(x + 15.0, tb.min.y + 24.0),
            ),
            colors.tint(Color32::from_rgb(235, 190, 74)),
        );
        x += 20.0;
        let title = if s.read_only {
            format!("{} (只读)", s.title)
        } else {
            s.title.clone()
        };
        r.draw_text(
            Vec2::new(x, tb.min.y + 9.0),
            &title,
            colors.text(Color32::from_rgb(230, 234, 242)),
            12.5,
            Some(130.0),
        );
        x += (title.chars().count().min(14) as f32 * 8.0 + 18.0).clamp(64.0, 140.0);

        if !s.read_only {
            for (label, accent, action) in [
                (
                    "+ 浮点",
                    Color32::from_rgb(76, 186, 114),
                    ToolbarAction::AddFloat,
                ),
                (
                    "+ 向量",
                    Color32::from_rgb(228, 160, 62),
                    ToolbarAction::AddVector,
                ),
                (
                    "+ 颜色",
                    Color32::from_rgb(206, 108, 198),
                    ToolbarAction::AddColor,
                ),
                (
                    "+ 事件",
                    Color32::from_rgb(224, 88, 88),
                    ToolbarAction::AddEvent,
                ),
            ] {
                let w = 50.0;
                let rect = Rect::from_min_max(Vec2::new(x, cy), Vec2::new(x + w, cy + btn_h));
                draw_chip_button(colors, r, rect, label, false, Some(accent));
                hits.push(HitRect { rect, action });
                x += w + 4.0;
            }
            x += 6.0;
        }

        r.draw_text(
            Vec2::new(x, tb.min.y + 10.0),
            "时长",
            colors.muted(Color32::from_rgb(162, 170, 184)),
            11.5,
            None,
        );
        x += 30.0;
        if !s.read_only {
            let minus = Rect::from_min_max(Vec2::new(x, cy), Vec2::new(x + 18.0, cy + btn_h));
            draw_chip_button(colors, r, minus, "-", false, None);
            hits.push(HitRect {
                rect: minus,
                action: ToolbarAction::LengthMinus,
            });
            x += 20.0;
        }
        let len_rect = Rect::from_min_max(Vec2::new(x, cy), Vec2::new(x + 48.0, cy + btn_h));
        draw_chip_button(
            colors,
            r,
            len_rect,
            &format!("{:.2}s", s.definition.length),
            false,
            None,
        );
        if !s.read_only {
            hits.push(HitRect {
                rect: len_rect,
                action: ToolbarAction::LengthScrub,
            });
        }
        x += 50.0;
        if !s.read_only {
            let plus = Rect::from_min_max(Vec2::new(x, cy), Vec2::new(x + 18.0, cy + btn_h));
            draw_chip_button(colors, r, plus, "+", false, None);
            hits.push(HitRect {
                rect: plus,
                action: ToolbarAction::LengthPlus,
            });
            x += 24.0;
        }

        // auto_play and ignore_time_dilation round-trip in saved curves, but
        // the VM has no host activation or dilation hook for these flags.
        for (label, active, action, w) in [
            (
                "末帧",
                s.definition.use_last_keyframe,
                ToolbarAction::ToggleUseLastKey,
                38.0,
            ),
            (
                "循环",
                s.definition.looping,
                ToolbarAction::ToggleLooping,
                38.0,
            ),
        ] {
            if x + w + 120.0 > tb.max.x {
                break;
            }
            let rect = Rect::from_min_max(Vec2::new(x, cy), Vec2::new(x + w, cy + btn_h));
            draw_chip_button(colors, r, rect, label, active, None);
            hits.push(HitRect { rect, action });
            x += w + 4.0;
        }

        let close_rect = Rect::from_min_max(
            Vec2::new(tb.max.x - 28.0, cy),
            Vec2::new(tb.max.x - 8.0, cy + btn_h),
        );
        draw_chip_button(colors, r, close_rect, "×", false, None);
        hits.push(HitRect {
            rect: close_rect,
            action: ToolbarAction::Close,
        });

        let fit_v = Rect::from_min_max(
            Vec2::new(close_rect.min.x - 42.0, cy),
            Vec2::new(close_rect.min.x - 6.0, cy + btn_h),
        );
        draw_chip_button(colors, r, fit_v, "适应Y", false, None);
        hits.push(HitRect {
            rect: fit_v,
            action: ToolbarAction::FitVertical,
        });

        let fit_h = Rect::from_min_max(
            Vec2::new(fit_v.min.x - 42.0, cy),
            Vec2::new(fit_v.min.x - 4.0, cy + btn_h),
        );
        draw_chip_button(colors, r, fit_h, "适应X", false, None);
        hits.push(HitRect {
            rect: fit_h,
            action: ToolbarAction::FitHorizontal,
        });

        // 2. 次级关键帧属性条（分量选择已移至左侧树形节点，此处仅显示当前选中关键帧属性与快捷菜单入口）
        let sb = self.subbar_rect();
        r.draw_rect(sb, Some(colors.field(Color32::from_rgb(27, 30, 36))), None);
        draw_line(
            r,
            Vec2::new(sb.min.x, sb.max.y),
            Vec2::new(sb.max.x, sb.max.y),
            stroke(colors.border(Color32::from_rgb(44, 49, 58)), 1.0),
        );
        let mut sx = sb.min.x + 10.0;
        let scy = sb.min.y + 4.0;
        if let Some(track) = s.definition.tracks.get(s.selected_track) {
            if let Some(sel) = s
                .selected_key
                .filter(|sel| sel.track_index == s.selected_track)
            {
                // 显示当前通道标签
                if let Some((ch_name, ch_col)) = channel_meta(&track.kind, sel.channel) {
                    let tag_r =
                        Rect::from_min_max(Vec2::new(sx, scy), Vec2::new(sx + 22.0, scy + 20.0));
                    r.draw_rounded_rect(tag_r, 3.0, Some(ch_col), None);
                    r.draw_text(
                        Vec2::new(tag_r.min.x + 6.0, tag_r.min.y + 3.0),
                        ch_name,
                        Color32::from_rgb(18, 20, 24),
                        11.0,
                        None,
                    );
                    sx += 28.0;
                }
                match &track.kind {
                    TimelineTrackKind::Event { keys } => {
                        if let Some(k) = keys.get(sel.key_index) {
                            sx = draw_stepper_group(
                                colors,
                                r,
                                &mut hits,
                                sx,
                                scy,
                                "时间",
                                &format!("{:.3}s", k.time),
                                !s.read_only,
                                ToolbarAction::KeyTimeMinus,
                                ToolbarAction::KeyTimePlus,
                            );
                        }
                    }
                    _ => {
                        if let Some(k) = float_keys(&track.kind, sel.channel)
                            .and_then(|ks| ks.get(sel.key_index))
                        {
                            sx = draw_stepper_group(
                                colors,
                                r,
                                &mut hits,
                                sx,
                                scy,
                                "时间",
                                &format!("{:.3}s", k.time),
                                !s.read_only,
                                ToolbarAction::KeyTimeMinus,
                                ToolbarAction::KeyTimePlus,
                            );
                            sx = draw_stepper_group(
                                colors,
                                r,
                                &mut hits,
                                sx + 8.0,
                                scy,
                                "值",
                                &format!("{:.3}", k.value),
                                !s.read_only,
                                ToolbarAction::KeyValueMinus,
                                ToolbarAction::KeyValuePlus,
                            );
                            if !s.read_only {
                                let interp_rect = Rect::from_min_max(
                                    Vec2::new(sx + 8.0, scy),
                                    Vec2::new(sx + 82.0, scy + 20.0),
                                );
                                draw_chip_button(
                                    colors,
                                    r,
                                    interp_rect,
                                    &format!("插值:{}", k.interp.label()),
                                    true,
                                    None,
                                );
                                hits.push(HitRect {
                                    rect: interp_rect,
                                    action: ToolbarAction::OpenInterpMenu,
                                });
                                sx += 86.0;

                                if k.interp.is_bezier() {
                                    let ht_rect = Rect::from_min_max(
                                        Vec2::new(sx + 4.0, scy),
                                        Vec2::new(sx + 88.0, scy + 20.0),
                                    );
                                    draw_chip_button(
                                        colors,
                                        r,
                                        ht_rect,
                                        &format!("手柄:{}", k.handle_right_type.label()),
                                        false,
                                        Some(handle_type_color(k.handle_right_type)),
                                    );
                                    hits.push(HitRect {
                                        rect: ht_rect,
                                        action: ToolbarAction::OpenHandleMenu,
                                    });
                                    sx += 92.0;
                                } else if k.interp.supports_easing() {
                                    let ease_rect = Rect::from_min_max(
                                        Vec2::new(sx + 4.0, scy),
                                        Vec2::new(sx + 88.0, scy + 20.0),
                                    );
                                    draw_chip_button(
                                        colors,
                                        r,
                                        ease_rect,
                                        &format!("缓动:{}", k.easing.label()),
                                        false,
                                        Some(Color32::from_rgb(106, 178, 228)),
                                    );
                                    hits.push(HitRect {
                                        rect: ease_rect,
                                        action: ToolbarAction::OpenEasingMenu,
                                    });
                                    sx += 92.0;
                                }
                            }
                        }
                    }
                }
                if !s.read_only {
                    let del_rect = Rect::from_min_max(
                        Vec2::new(sx + 6.0, scy),
                        Vec2::new(sx + 58.0, scy + 20.0),
                    );
                    draw_chip_button(
                        colors,
                        r,
                        del_rect,
                        "删除帧",
                        false,
                        Some(Color32::from_rgb(220, 90, 90)),
                    );
                    hits.push(HitRect {
                        rect: del_rect,
                        action: ToolbarAction::DeleteKey,
                    });
                }
            } else {
                let sample_summary = format_track_sample(track, s.cursor_time);
                let hint = format!(
                    "游标 {:.2}s · {}   (右键打开曲线菜单 · 拖动控制柄调曲线 · 双指滑动平移 · 捏合缩放)",
                    s.cursor_time, sample_summary
                );
                r.draw_text(
                    Vec2::new(sx, sb.min.y + 7.0),
                    &hint,
                    colors.muted(Color32::from_rgb(150, 158, 174)),
                    11.5,
                    Some((sb.max.x - sx - 8.0).max(0.0)),
                );
            }
        } else {
            r.draw_text(
                Vec2::new(sx, sb.min.y + 7.0),
                "暂无轨道，点击上方 + 浮点 / + 向量 / + 颜色 / + 事件 添加轨道",
                colors.muted(Color32::from_rgb(150, 158, 174)),
                11.5,
                None,
            );
        }

        // 3. 左侧树形轨道与分量列表（Blender Channel Tree 风格）
        let list = self.track_list_rect();
        r.draw_rect(
            list,
            Some(colors.field(Color32::from_rgb(26, 29, 35))),
            None,
        );
        draw_line(
            r,
            Vec2::new(list.max.x, list.min.y),
            Vec2::new(list.max.x, list.max.y),
            stroke(colors.border(Color32::from_rgb(48, 53, 64)), 1.0),
        );
        r.push_clip(list);
        let mut y = list.min.y + 4.0;
        for (i, track) in s.definition.tracks.iter().enumerate() {
            if y > list.max.y {
                break;
            }
            let multi_ch = channel_count(&track.kind) > 1;
            let expanded = s.is_track_expanded(track);
            let row = Rect::from_min_max(
                Vec2::new(list.min.x + 4.0, y),
                Vec2::new(list.max.x - 4.0, y + TRACK_ROW_H - 2.0),
            );
            let selected = i == s.selected_track;
            r.draw_rounded_rect(
                row,
                4.0,
                Some(if selected {
                    colors.selection(Color32::from_rgb(41, 56, 78))
                } else {
                    colors.surface(Color32::from_rgb(33, 37, 45))
                }),
                selected.then_some(stroke(colors.accent(Color32::from_rgb(72, 118, 188)), 1.0)),
            );

            // 展开/折叠三角（仅向量/颜色轨道）
            let mut tx = row.min.x + 4.0;
            if multi_ch {
                let tri_r = Rect::from_min_max(
                    Vec2::new(tx, row.min.y + 3.0),
                    Vec2::new(tx + 14.0, row.max.y - 3.0),
                );
                r.draw_text(
                    Vec2::new(tri_r.min.x + 2.0, tri_r.min.y + 3.0),
                    if expanded { "▾" } else { "▸" },
                    colors.muted(Color32::from_rgb(174, 182, 198)),
                    11.0,
                    None,
                );
                hits.push(HitRect {
                    rect: tri_r,
                    action: ToolbarAction::ToggleExpandTrack(i),
                });
                tx += 14.0;
            } else {
                tx += 2.0;
            }

            let (badge, badge_col) = track_badge(&track.kind);
            let badge_rect = Rect::from_min_max(
                Vec2::new(tx, row.min.y + 5.0),
                Vec2::new(tx + 16.0, row.max.y - 5.0),
            );
            r.draw_rounded_rect(badge_rect, 3.0, Some(badge_col), None);
            r.draw_text(
                Vec2::new(badge_rect.min.x + 4.5, badge_rect.min.y + 1.5),
                badge,
                Color32::from_rgb(18, 20, 24),
                10.5,
                None,
            );
            let name_x = badge_rect.max.x + 6.0;
            if self.renaming_track == Some(i) {
                r.render_widget(&self.rename_input);
            } else {
                r.draw_text(
                    Vec2::new(name_x, row.min.y + 6.5),
                    &track.name,
                    colors.text(Color32::from_rgb(226, 232, 242)),
                    11.5,
                    Some((row.max.x - name_x - if s.read_only { 6.0 } else { 54.0 }).max(20.0)),
                );
            }

            if !s.read_only {
                let del_r = Rect::from_min_max(
                    Vec2::new(row.max.x - 18.0, row.min.y + 4.0),
                    Vec2::new(row.max.x - 3.0, row.max.y - 4.0),
                );
                let dn_r = Rect::from_min_max(
                    Vec2::new(del_r.min.x - 16.0, row.min.y + 4.0),
                    Vec2::new(del_r.min.x - 1.0, row.max.y - 4.0),
                );
                let up_r = Rect::from_min_max(
                    Vec2::new(dn_r.min.x - 16.0, row.min.y + 4.0),
                    Vec2::new(dn_r.min.x - 1.0, row.max.y - 4.0),
                );
                r.draw_text(
                    up_r.min + Vec2::new(2.5, 2.0),
                    "↑",
                    colors.muted(Color32::from_rgb(154, 162, 178)),
                    10.5,
                    None,
                );
                r.draw_text(
                    dn_r.min + Vec2::new(2.5, 2.0),
                    "↓",
                    colors.muted(Color32::from_rgb(154, 162, 178)),
                    10.5,
                    None,
                );
                r.draw_text(
                    del_r.min + Vec2::new(2.5, 1.5),
                    "×",
                    colors.danger(Color32::from_rgb(218, 108, 108)),
                    11.5,
                    None,
                );
                hits.push(HitRect {
                    rect: up_r,
                    action: ToolbarAction::MoveTrackUp(i),
                });
                hits.push(HitRect {
                    rect: dn_r,
                    action: ToolbarAction::MoveTrackDown(i),
                });
                hits.push(HitRect {
                    rect: del_r,
                    action: ToolbarAction::DeleteTrack(i),
                });
            }
            let select_r = Rect::from_min_max(
                Vec2::new(badge_rect.min.x, row.min.y),
                Vec2::new(
                    if s.read_only {
                        row.max.x
                    } else {
                        row.max.x - 52.0
                    },
                    row.max.y,
                ),
            );
            hits.push(HitRect {
                rect: select_r,
                action: ToolbarAction::SelectTrack(i),
            });
            y += TRACK_ROW_H;

            // 展开的子分量节点（向量 X/Y/Z 或 颜色 R/G/B/A）
            if expanded {
                let ch_count = channel_count(&track.kind);
                for ch in 0..ch_count {
                    if y > list.max.y {
                        break;
                    }
                    let Some((ch_label, ch_color)) = channel_meta(&track.kind, ch) else {
                        continue;
                    };
                    let ch_color = colors.tint(ch_color);
                    let ch_row = Rect::from_min_max(
                        Vec2::new(list.min.x + 18.0, y),
                        Vec2::new(list.max.x - 4.0, y + CHANNEL_ROW_H - 2.0),
                    );
                    let ch_selected = i == s.selected_track && ch == s.selected_channel;
                    let visible = s.is_channel_visible(track, ch);
                    r.draw_rounded_rect(
                        ch_row,
                        3.0,
                        Some(if ch_selected {
                            colors.selection(Color32::from_rgb(48, 72, 104))
                        } else {
                            colors.field(Color32::from_rgb(30, 33, 40))
                        }),
                        ch_selected.then_some(stroke(ch_color, 1.0)),
                    );
                    // Blender 风格左侧分量色条
                    r.draw_rect(
                        Rect::from_min_max(
                            Vec2::new(ch_row.min.x + 1.0, ch_row.min.y + 2.0),
                            Vec2::new(ch_row.min.x + 5.0, ch_row.max.y - 2.0),
                        ),
                        Some(if visible {
                            ch_color
                        } else {
                            colors.outline(Color32::from_rgb(80, 86, 98))
                        }),
                        None,
                    );
                    let full_ch_label = format!("{} 分量", ch_label);
                    r.draw_text(
                        Vec2::new(ch_row.min.x + 11.0, ch_row.min.y + 4.5),
                        &full_ch_label,
                        if !visible {
                            colors.muted(Color32::from_rgb(106, 112, 126))
                        } else if ch_selected {
                            colors.text(Color32::from_rgb(244, 248, 255))
                        } else {
                            colors.text(Color32::from_rgb(198, 206, 220))
                        },
                        11.0,
                        Some(ch_row.width() - 36.0),
                    );
                    // 可见性切换按钮
                    let eye_r = Rect::from_min_max(
                        Vec2::new(ch_row.max.x - 22.0, ch_row.min.y + 2.0),
                        Vec2::new(ch_row.max.x - 4.0, ch_row.max.y - 2.0),
                    );
                    r.draw_text(
                        Vec2::new(eye_r.min.x + 4.0, eye_r.min.y + 2.5),
                        if visible { "●" } else { "○" },
                        if visible {
                            ch_color
                        } else {
                            colors.muted(Color32::from_rgb(100, 106, 118))
                        },
                        10.5,
                        None,
                    );
                    hits.push(HitRect {
                        rect: eye_r,
                        action: ToolbarAction::ToggleChannelVisible(i, ch),
                    });
                    hits.push(HitRect {
                        rect: Rect::from_min_max(ch_row.min, Vec2::new(eye_r.min.x, ch_row.max.y)),
                        action: ToolbarAction::SelectTrackChannel(i, ch),
                    });
                    y += CHANNEL_ROW_H;
                }
            }
        }
        r.pop_clip();

        // 4. 右侧标尺与曲线画布
        let outer = self.canvas_outer_rect();
        if outer.width() > 48.0 && outer.height() > 36.0 {
            let track = s.definition.tracks.get(s.selected_track);
            let is_color = track.is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
            let is_event = track.is_some_and(|t| matches!(t.kind, TimelineTrackKind::Event { .. }));
            let ruler = self.ruler_rect();
            let plot = self.plot_rect(is_color);

            r.push_clip(outer);
            r.draw_rect(
                ruler,
                Some(colors.field(Color32::from_rgb(30, 33, 40))),
                None,
            );
            draw_line(
                r,
                Vec2::new(ruler.min.x, ruler.max.y),
                Vec2::new(ruler.max.x, ruler.max.y),
                stroke(colors.border(Color32::from_rgb(52, 57, 68)), 1.0),
            );
            r.draw_rect(
                plot,
                Some(colors.surface(Color32::from_rgb(36, 38, 44))),
                None,
            );

            // 超出有效时长的阴影区域
            let eff_x = Self::time_to_x(&s, plot, s.definition.effective_length());
            let zero_x = Self::time_to_x(&s, plot, 0.0);
            if zero_x > plot.min.x {
                r.draw_rect(
                    Rect::from_min_max(plot.min, Vec2::new(zero_x.min(plot.max.x), plot.max.y)),
                    Some(colors.border(Color32::from_rgb(16, 18, 22)).with_alpha(115)),
                    None,
                );
            }
            if eff_x < plot.max.x {
                r.draw_rect(
                    Rect::from_min_max(Vec2::new(eff_x.max(plot.min.x), plot.min.y), plot.max),
                    Some(colors.border(Color32::from_rgb(16, 18, 22)).with_alpha(115)),
                    None,
                );
            }

            // 时间轴网格与刻度
            let time_step = nice_step((s.time_max - s.time_min) / 8.0);
            let first_t = (s.time_min / time_step).floor() * time_step;
            let mut t = first_t;
            let mut guard = 0;
            while t <= s.time_max + time_step && guard < 80 {
                let gx = Self::time_to_x(&s, plot, t);
                if gx >= plot.min.x - 1.0 && gx <= plot.max.x + 1.0 {
                    let is_zero = t.abs() < 1e-6;
                    draw_line(
                        r,
                        Vec2::new(gx, plot.min.y),
                        Vec2::new(gx, plot.max.y),
                        stroke(
                            if is_zero {
                                colors.outline(Color32::from_rgb(105, 114, 130))
                            } else {
                                colors.border(Color32::from_rgb(50, 54, 64))
                            },
                            1.0,
                        ),
                    );
                    r.draw_text(
                        Vec2::new(gx + 3.0, ruler.min.y + 4.0),
                        &format!("{:.2}", if is_zero { 0.0 } else { t }),
                        colors.muted(Color32::from_rgb(164, 172, 188)),
                        10.5,
                        None,
                    );
                }
                t += time_step;
                guard += 1;
            }

            if eff_x >= plot.min.x && eff_x <= plot.max.x {
                draw_line(
                    r,
                    Vec2::new(eff_x, plot.min.y),
                    Vec2::new(eff_x, plot.max.y),
                    stroke(Color32::from_rgb(208, 122, 68), 1.5),
                );
            }

            // 值轴网格与刻度
            if !is_event {
                let val_step = nice_step((s.val_max - s.val_min) / 5.0);
                let first_v = (s.val_min / val_step).floor() * val_step;
                let mut v = first_v;
                let mut vguard = 0;
                while v <= s.val_max + val_step && vguard < 60 {
                    let gy = Self::val_to_y(&s, plot, v);
                    if gy >= plot.min.y - 1.0 && gy <= plot.max.y + 1.0 {
                        let is_zero = v.abs() < 1e-6;
                        draw_line(
                            r,
                            Vec2::new(plot.min.x, gy),
                            Vec2::new(plot.max.x, gy),
                            stroke(
                                if is_zero {
                                    colors.outline(Color32::from_rgb(126, 134, 150))
                                } else {
                                    colors.border(Color32::from_rgb(50, 54, 64))
                                },
                                if is_zero { 1.2 } else { 1.0 },
                            ),
                        );
                        r.draw_text(
                            Vec2::new(outer.min.x + 4.0, gy - 6.0),
                            &format!("{:.2}", if is_zero { 0.0 } else { v }),
                            colors.muted(Color32::from_rgb(154, 162, 178)),
                            10.0,
                            Some(36.0),
                        );
                    }
                    v += val_step;
                    vguard += 1;
                }
            }

            // 颜色轨道实时渐变预览条
            if is_color && let Some(track) = track {
                let cbar = self.color_bar_rect();
                let segs = 48usize;
                for i in 0..segs {
                    let u0 = i as f32 / segs as f32;
                    let u1 = (i + 1) as f32 / segs as f32;
                    let x0 = cbar.min.x + u0 * cbar.width();
                    let x1 = cbar.min.x + u1 * cbar.width();
                    let sample_t = Self::x_to_time(&s, plot, (x0 + x1) * 0.5);
                    if let Some([cr, cg, cb, ca]) = track.sample_color(sample_t) {
                        let col = Color32::from_rgba_unmultiplied(
                            (cr * 255.0).round() as u8,
                            (cg * 255.0).round() as u8,
                            (cb * 255.0).round() as u8,
                            (ca * 255.0).round().max(40.0) as u8,
                        );
                        r.draw_rect(
                            Rect::from_min_max(
                                Vec2::new(x0, cbar.min.y),
                                Vec2::new(x1 + 0.5, cbar.max.y),
                            ),
                            Some(col),
                            None,
                        );
                    }
                }
                r.draw_rect(
                    cbar,
                    None,
                    Some(stroke(colors.border(Color32::from_rgb(70, 76, 88)), 1.0)),
                );
            }

            // 绘制当前轨道曲线、贝塞尔控制柄与关键帧
            r.push_clip(plot);
            if let Some(track) = track {
                match &track.kind {
                    TimelineTrackKind::Float { keys } => {
                        draw_curve(
                            r,
                            &s,
                            plot,
                            keys,
                            colors.tint(Color32::from_rgb(142, 228, 78)),
                            2.2,
                        );
                        draw_bezier_handles(
                            colors,
                            r,
                            &s,
                            plot,
                            keys,
                            s.selected_track,
                            0,
                            s.selected_key,
                        );
                        draw_float_keys(
                            r,
                            &s,
                            plot,
                            keys,
                            s.selected_track,
                            0,
                            s.selected_key,
                            true,
                        );
                    }
                    TimelineTrackKind::Vector { x, y, z } => {
                        let curves = [
                            (0, x, Color32::from_rgb(232, 92, 92)),
                            (1, y, Color32::from_rgb(122, 224, 96)),
                            (2, z, Color32::from_rgb(86, 156, 236)),
                        ];
                        // 先画非激活可见曲线，再画激活曲线保证前景清晰
                        for (ch, keys, col) in curves {
                            if ch != s.selected_channel && s.is_channel_visible(track, ch) {
                                let dim = colors.tint(col).with_alpha(125);
                                draw_curve(r, &s, plot, keys, dim, 1.2);
                                draw_float_keys(
                                    r,
                                    &s,
                                    plot,
                                    keys,
                                    s.selected_track,
                                    ch,
                                    s.selected_key,
                                    false,
                                );
                            }
                        }
                        for (ch, keys, col) in curves {
                            if ch == s.selected_channel && s.is_channel_visible(track, ch) {
                                draw_curve(r, &s, plot, keys, colors.tint(col), 2.3);
                                draw_bezier_handles(
                                    colors,
                                    r,
                                    &s,
                                    plot,
                                    keys,
                                    s.selected_track,
                                    ch,
                                    s.selected_key,
                                );
                                draw_float_keys(
                                    r,
                                    &s,
                                    plot,
                                    keys,
                                    s.selected_track,
                                    ch,
                                    s.selected_key,
                                    true,
                                );
                            }
                        }
                    }
                    TimelineTrackKind::Color { r: cr, g, b, a } => {
                        let curves = [
                            (0, cr, Color32::from_rgb(232, 92, 92)),
                            (1, g, Color32::from_rgb(122, 224, 96)),
                            (2, b, Color32::from_rgb(86, 156, 236)),
                            (3, a, Color32::from_rgb(196, 202, 214)),
                        ];
                        for (ch, keys, col) in curves {
                            if ch != s.selected_channel && s.is_channel_visible(track, ch) {
                                let dim = colors.tint(col).with_alpha(125);
                                draw_curve(r, &s, plot, keys, dim, 1.2);
                                draw_float_keys(
                                    r,
                                    &s,
                                    plot,
                                    keys,
                                    s.selected_track,
                                    ch,
                                    s.selected_key,
                                    false,
                                );
                            }
                        }
                        for (ch, keys, col) in curves {
                            if ch == s.selected_channel && s.is_channel_visible(track, ch) {
                                draw_curve(r, &s, plot, keys, colors.tint(col), 2.3);
                                draw_bezier_handles(
                                    colors,
                                    r,
                                    &s,
                                    plot,
                                    keys,
                                    s.selected_track,
                                    ch,
                                    s.selected_key,
                                );
                                draw_float_keys(
                                    r,
                                    &s,
                                    plot,
                                    keys,
                                    s.selected_track,
                                    ch,
                                    s.selected_key,
                                    true,
                                );
                            }
                        }
                    }
                    TimelineTrackKind::Event { keys } => {
                        let mid_y = (plot.min.y + plot.max.y) * 0.5;
                        draw_line(
                            r,
                            Vec2::new(plot.min.x, mid_y),
                            Vec2::new(plot.max.x, mid_y),
                            stroke(Color32::from_rgb(98, 72, 76), 1.5),
                        );
                        for (ki, k) in keys.iter().enumerate() {
                            let kx = Self::time_to_x(&s, plot, k.time);
                            let selected = s.selected_key
                                == Some(KeySelection {
                                    track_index: s.selected_track,
                                    channel: 0,
                                    key_index: ki,
                                });
                            draw_line(
                                r,
                                Vec2::new(kx, plot.min.y),
                                Vec2::new(kx, plot.max.y),
                                stroke(
                                    if selected {
                                        Color32::from_rgb(96, 184, 255)
                                    } else {
                                        Color32::from_rgb(224, 88, 88)
                                    },
                                    1.5,
                                ),
                            );
                            draw_diamond(
                                r,
                                Vec2::new(kx, mid_y),
                                6.0,
                                if selected {
                                    Color32::from_rgb(76, 178, 255)
                                } else {
                                    Color32::from_rgb(236, 98, 98)
                                },
                            );
                        }
                    }
                }
            }
            r.pop_clip();

            // 播放预览游标线（Blender 风格蓝色标头游标）
            let cx = Self::time_to_x(&s, plot, s.cursor_time);
            if cx >= plot.min.x && cx <= plot.max.x {
                draw_line(
                    r,
                    Vec2::new(cx, ruler.min.y),
                    Vec2::new(cx, plot.max.y),
                    stroke(colors.accent(Color32::from_rgb(86, 146, 232)), 1.6),
                );
                r.draw_rounded_rect(
                    Rect::from_min_max(
                        Vec2::new(cx - 16.0, ruler.min.y + 1.0),
                        Vec2::new(cx + 16.0, ruler.max.y - 2.0),
                    ),
                    3.0,
                    Some(colors.accent(Color32::from_rgb(72, 126, 212))),
                    None,
                );
                r.draw_text(
                    Vec2::new(cx - 12.0, ruler.min.y + 4.0),
                    &format!("{:.1}", s.cursor_time),
                    colors
                        .0
                        .map_or(Color32::from_rgb(245, 248, 255), |p| p.on_accent),
                    10.0,
                    Some(26.0),
                );
            }
            r.pop_clip();
        }

        // 5. 顶层悬浮右键菜单（F-Curve Context Menu）
        if let Some(menu) = self.context_menu {
            self.render_context_menu(r, &s, menu);
        } else {
            self.menu_hits.borrow_mut().clear();
            self.menu_rects.borrow_mut().clear();
        }

        r.pop_clip();
    }
}

// 密集关键帧可能没有合法的毫秒网格点，此时保留原时间，仍可编辑值。
pub(super) fn bounded_key_time(time: f64, minimum: f64, maximum: f64, original: f64) -> f64 {
    let low = (minimum * 1000.0).ceil();
    let high = (maximum * 1000.0).floor();
    if low > high || !time.is_finite() {
        original
    } else {
        (time * 1000.0).round().clamp(low, high) / 1000.0
    }
}

pub(super) fn contains(r: Rect, p: Vec2) -> bool {
    p.x >= r.min.x && p.x <= r.max.x && p.y >= r.min.y && p.y <= r.max.y
}

pub(super) fn handle_type_color(ht: TimelineHandleType) -> Color32 {
    match ht {
        TimelineHandleType::Free => Color32::from_rgb(228, 92, 92),
        TimelineHandleType::Aligned => Color32::from_rgb(138, 224, 96),
        TimelineHandleType::Vector => Color32::from_rgb(86, 198, 206),
        TimelineHandleType::Auto => Color32::from_rgb(232, 192, 82),
        TimelineHandleType::AutoClamped => Color32::from_rgb(236, 152, 74),
    }
}

/// 按屏幕位移 `screen_delta` 平移时间轴与值轴视口。
pub(super) fn pan_plot(s: &mut TimelinePanelState, plot: Rect, screen_delta: Vec2) {
    let dt = -(screen_delta.x / plot.width().max(1.0)) as f64 * (s.time_max - s.time_min);
    let dv = (screen_delta.y / plot.height().max(1.0)) as f64 * (s.val_max - s.val_min);
    s.time_min += dt;
    s.time_max += dt;
    s.val_min += dv;
    s.val_max += dv;
    s.bump();
}

pub(super) fn stroke(color: Color32, width: f32) -> StrokeStyle {
    StrokeStyle { color, width }
}

pub(super) fn draw_line(r: &mut Renderer, a: Vec2, b: Vec2, style: StrokeStyle) {
    r.draw_polyline(&[a, b], style, false);
}

pub(super) fn channel_count(kind: &TimelineTrackKind) -> usize {
    match kind {
        TimelineTrackKind::Float { .. } | TimelineTrackKind::Event { .. } => 1,
        TimelineTrackKind::Vector { .. } => 3,
        TimelineTrackKind::Color { .. } => 4,
    }
}

pub(super) fn channel_meta(kind: &TimelineTrackKind, ch: usize) -> Option<(&'static str, Color32)> {
    match (kind, ch) {
        (TimelineTrackKind::Vector { .. }, 0) => Some(("X", Color32::from_rgb(232, 92, 92))),
        (TimelineTrackKind::Vector { .. }, 1) => Some(("Y", Color32::from_rgb(122, 224, 96))),
        (TimelineTrackKind::Vector { .. }, 2) => Some(("Z", Color32::from_rgb(86, 156, 236))),
        (TimelineTrackKind::Color { .. }, 0) => Some(("R", Color32::from_rgb(232, 92, 92))),
        (TimelineTrackKind::Color { .. }, 1) => Some(("G", Color32::from_rgb(122, 224, 96))),
        (TimelineTrackKind::Color { .. }, 2) => Some(("B", Color32::from_rgb(86, 156, 236))),
        (TimelineTrackKind::Color { .. }, 3) => Some(("A", Color32::from_rgb(196, 202, 214))),
        _ => None,
    }
}

pub(super) fn key_count(track: &TimelineTrack, channel: usize) -> usize {
    match &track.kind {
        TimelineTrackKind::Event { keys } => keys.len(),
        _ => float_keys(&track.kind, channel).map_or(0, |k| k.len()),
    }
}

pub(super) fn float_keys(kind: &TimelineTrackKind, channel: usize) -> Option<&[TimelineFloatKey]> {
    match (kind, channel) {
        (TimelineTrackKind::Float { keys }, 0) => Some(keys),
        (TimelineTrackKind::Vector { x, .. }, 0) => Some(x),
        (TimelineTrackKind::Vector { y, .. }, 1) => Some(y),
        (TimelineTrackKind::Vector { z, .. }, 2) => Some(z),
        (TimelineTrackKind::Color { r, .. }, 0) => Some(r),
        (TimelineTrackKind::Color { g, .. }, 1) => Some(g),
        (TimelineTrackKind::Color { b, .. }, 2) => Some(b),
        (TimelineTrackKind::Color { a, .. }, 3) => Some(a),
        _ => None,
    }
}

pub(super) fn float_keys_mut(
    kind: &mut TimelineTrackKind,
    channel: usize,
) -> Option<&mut Vec<TimelineFloatKey>> {
    match (kind, channel) {
        (TimelineTrackKind::Float { keys }, 0) => Some(keys),
        (TimelineTrackKind::Vector { x, .. }, 0) => Some(x),
        (TimelineTrackKind::Vector { y, .. }, 1) => Some(y),
        (TimelineTrackKind::Vector { z, .. }, 2) => Some(z),
        (TimelineTrackKind::Color { r, .. }, 0) => Some(r),
        (TimelineTrackKind::Color { g, .. }, 1) => Some(g),
        (TimelineTrackKind::Color { b, .. }, 2) => Some(b),
        (TimelineTrackKind::Color { a, .. }, 3) => Some(a),
        _ => None,
    }
}

pub(super) fn track_badge(kind: &TimelineTrackKind) -> (&'static str, Color32) {
    match kind {
        TimelineTrackKind::Float { .. } => ("F", Color32::from_rgb(76, 186, 114)),
        TimelineTrackKind::Vector { .. } => ("V", Color32::from_rgb(228, 160, 62)),
        TimelineTrackKind::Color { .. } => ("C", Color32::from_rgb(206, 108, 198)),
        TimelineTrackKind::Event { .. } => ("E", Color32::from_rgb(224, 88, 88)),
    }
}

pub(super) fn format_track_sample(track: &TimelineTrack, seconds: f64) -> String {
    match &track.kind {
        TimelineTrackKind::Float { .. } => {
            format!("值 {:.3}", track.sample_float(seconds).unwrap_or(0.0))
        }
        TimelineTrackKind::Vector { .. } => {
            let [x, y, z] = track.sample_vector(seconds).unwrap_or([0.0; 3]);
            format!("({x:.2}, {y:.2}, {z:.2})")
        }
        TimelineTrackKind::Color { .. } => {
            let [r, g, b, a] = track.sample_color(seconds).unwrap_or([0.0; 4]);
            format!("RGBA({r:.2}, {g:.2}, {b:.2}, {a:.2})")
        }
        TimelineTrackKind::Event { keys } => format!("事件帧 {} 个", keys.len()),
    }
}

pub(super) fn draw_chip_button(
    colors: crate::blueprint_theme::CanvasColors,
    r: &mut Renderer,
    rect: Rect,
    label: &str,
    active: bool,
    accent: Option<Color32>,
) {
    let fill = if active {
        colors.accent(Color32::from_rgb(56, 98, 156))
    } else {
        colors.surface(Color32::from_rgb(42, 46, 56))
    };
    let border = accent.filter(|_| !active).unwrap_or_else(|| {
        if active {
            colors.accent(Color32::from_rgb(96, 158, 240))
        } else {
            colors.border(Color32::from_rgb(64, 70, 84))
        }
    });
    r.draw_rounded_rect(rect, 4.0, Some(fill), Some(stroke(border, 1.0)));
    r.draw_text(
        Vec2::new(rect.min.x + 5.0, rect.min.y + 3.5),
        label,
        if active {
            colors
                .0
                .map_or(Color32::from_rgb(242, 246, 255), |p| p.on_accent)
        } else {
            colors.text(Color32::from_rgb(212, 218, 230))
        },
        11.0,
        Some((rect.width() - 6.0).max(0.0)),
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_stepper_group(
    colors: crate::blueprint_theme::CanvasColors,
    r: &mut Renderer,
    hits: &mut Vec<HitRect>,
    mut x: f32,
    y: f32,
    label: &str,
    value: &str,
    editable: bool,
    minus_action: ToolbarAction,
    plus_action: ToolbarAction,
) -> f32 {
    r.draw_text(
        Vec2::new(x, y + 3.0),
        label,
        colors.muted(Color32::from_rgb(156, 164, 180)),
        11.0,
        None,
    );
    x += label.chars().count() as f32 * 11.0 + 6.0;
    if editable {
        let m = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + 18.0, y + 20.0));
        draw_chip_button(colors, r, m, "-", false, None);
        hits.push(HitRect {
            rect: m,
            action: minus_action,
        });
        x += 20.0;
    }
    let val_r = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + 56.0, y + 20.0));
    draw_chip_button(colors, r, val_r, value, false, None);
    x += 58.0;
    if editable {
        let p = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + 18.0, y + 20.0));
        draw_chip_button(colors, r, p, "+", false, None);
        hits.push(HitRect {
            rect: p,
            action: plus_action,
        });
        x += 20.0;
    }
    x
}

pub(super) fn draw_curve(
    r: &mut Renderer,
    s: &TimelinePanelState,
    plot: Rect,
    keys: &[TimelineFloatKey],
    color: Color32,
    width: f32,
) {
    if keys.is_empty() {
        return;
    }
    let samples = ((plot.width() / 3.0).round() as usize).clamp(48, 320);
    let mut prev: Option<Vec2> = None;
    for i in 0..=samples {
        let u = i as f32 / samples as f32;
        let px = plot.min.x + u * plot.width();
        let t = BlueprintTimelinePanel::x_to_time(s, plot, px);
        let v = sample_float_keys(keys, t);
        let py = BlueprintTimelinePanel::val_to_y(s, plot, v);
        let pt = Vec2::new(px, py);
        if let Some(p0) = prev {
            draw_line(r, p0, pt, stroke(color, width));
        }
        prev = Some(pt);
    }
}

/// 绘制 Blender 风格贝塞尔控制柄（选中关键帧高亮显示，其余贝塞尔关键帧弱化显示）。
pub(super) fn draw_bezier_handles(
    colors: crate::blueprint_theme::CanvasColors,
    r: &mut Renderer,
    s: &TimelinePanelState,
    plot: Rect,
    keys: &[TimelineFloatKey],
    track_index: usize,
    channel: usize,
    selected: Option<KeySelection>,
) {
    for (ki, key) in keys.iter().enumerate() {
        let prev_is_bezier = ki > 0 && keys[ki - 1].interp.is_bezier();
        let cur_is_bezier = key.interp.is_bezier();
        if !prev_is_bezier && !cur_is_bezier {
            continue;
        }
        let is_sel = selected
            == Some(KeySelection {
                track_index,
                channel,
                key_index: ki,
            });
        let center = Vec2::new(
            BlueprintTimelinePanel::time_to_x(s, plot, key.time),
            BlueprintTimelinePanel::val_to_y(s, plot, key.value),
        );

        let draw_arm = |r: &mut Renderer, handle: [f64; 2], ht: TimelineHandleType| {
            let hp = Vec2::new(
                BlueprintTimelinePanel::time_to_x(s, plot, handle[0]),
                BlueprintTimelinePanel::val_to_y(s, plot, handle[1]),
            );
            let base = colors.tint(handle_type_color(ht));
            let line_col = if is_sel {
                base
            } else {
                Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 105)
            };
            draw_line(
                r,
                center,
                hp,
                stroke(line_col, if is_sel { 1.6 } else { 1.0 }),
            );
            let rad = if is_sel { 4.2 } else { 3.0 };
            let cap_rect = Rect::from_min_max(hp - Vec2::splat(rad), hp + Vec2::splat(rad));
            r.draw_rounded_rect(
                cap_rect,
                rad,
                Some(colors.surface(Color32::from_rgb(26, 28, 34))),
                Some(stroke(
                    if is_sel {
                        colors.accent(Color32::from_rgb(245, 248, 255))
                    } else {
                        line_col
                    },
                    if is_sel { 1.6 } else { 1.1 },
                )),
            );
        };

        if prev_is_bezier || is_sel {
            draw_arm(r, key.handle_left, key.handle_left_type);
        }
        if cur_is_bezier || is_sel {
            draw_arm(r, key.handle_right, key.handle_right_type);
        }
    }
}

pub(super) fn draw_float_keys(
    r: &mut Renderer,
    s: &TimelinePanelState,
    plot: Rect,
    keys: &[TimelineFloatKey],
    track_index: usize,
    channel: usize,
    selected: Option<KeySelection>,
    is_active_channel: bool,
) {
    for (ki, key) in keys.iter().enumerate() {
        let pos = Vec2::new(
            BlueprintTimelinePanel::time_to_x(s, plot, key.time),
            BlueprintTimelinePanel::val_to_y(s, plot, key.value),
        );
        let is_sel = selected
            == Some(KeySelection {
                track_index,
                channel,
                key_index: ki,
            });
        let fill = if is_sel {
            Color32::from_rgb(255, 168, 56)
        } else if !is_active_channel {
            Color32::from_rgba_unmultiplied(180, 186, 198, 140)
        } else {
            match key.interp {
                TimelineInterpMode::Constant => Color32::from_rgb(242, 198, 92),
                TimelineInterpMode::Linear => Color32::from_rgb(236, 240, 248),
                TimelineInterpMode::Bezier => Color32::from_rgb(142, 232, 134),
                _ => Color32::from_rgb(112, 196, 248),
            }
        };
        let radius = if is_sel {
            5.2
        } else if is_active_channel {
            4.2
        } else {
            3.2
        };
        draw_diamond(r, pos, radius, fill);
    }
}

pub(super) fn draw_diamond(r: &mut Renderer, center: Vec2, radius: f32, fill: Color32) {
    let rect = Rect::from_min_max(center - Vec2::splat(radius), center + Vec2::splat(radius));
    r.draw_rounded_rect(
        rect,
        radius * 0.45,
        Some(fill),
        Some(stroke(Color32::from_rgb(16, 18, 22), 1.3)),
    );
}

pub(super) fn hit_test_handle(
    s: &TimelinePanelState,
    plot: Rect,
    point: Vec2,
) -> Option<(KeySelection, bool)> {
    let sel = s.selected_key?;
    let track = s.definition.tracks.get(sel.track_index)?;
    let keys = float_keys(&track.kind, sel.channel)?;
    let key = keys.get(sel.key_index)?;
    let prev_is_bezier = sel.key_index > 0 && keys[sel.key_index - 1].interp.is_bezier();
    let cur_is_bezier = key.interp.is_bezier();
    if !prev_is_bezier && !cur_is_bezier {
        return None;
    }
    let lp = Vec2::new(
        BlueprintTimelinePanel::time_to_x(s, plot, key.handle_left[0]),
        BlueprintTimelinePanel::val_to_y(s, plot, key.handle_left[1]),
    );
    let rp = Vec2::new(
        BlueprintTimelinePanel::time_to_x(s, plot, key.handle_right[0]),
        BlueprintTimelinePanel::val_to_y(s, plot, key.handle_right[1]),
    );
    let dl = point.distance(lp);
    let dr = point.distance(rp);
    if dl <= HANDLE_HIT_RADIUS && dl <= dr {
        Some((sel, false))
    } else if dr <= HANDLE_HIT_RADIUS {
        Some((sel, true))
    } else {
        None
    }
}

pub(super) fn hit_test_key(s: &TimelinePanelState, plot: Rect, point: Vec2) -> Option<KeySelection> {
    let track = s.definition.tracks.get(s.selected_track)?;
    match &track.kind {
        TimelineTrackKind::Event { keys } => {
            let mid_y = (plot.min.y + plot.max.y) * 0.5;
            for (ki, k) in keys.iter().enumerate() {
                let pos = Vec2::new(BlueprintTimelinePanel::time_to_x(s, plot, k.time), mid_y);
                if (point.x - pos.x).abs() <= KEY_HIT_RADIUS && (point.y - pos.y).abs() <= 24.0 {
                    return Some(KeySelection {
                        track_index: s.selected_track,
                        channel: 0,
                        key_index: ki,
                    });
                }
            }
            None
        }
        _ => {
            // 先检测当前激活通道，再检测同一轨道的其他可见分量通道
            let ch_count = channel_count(&track.kind);
            let mut order = Vec::with_capacity(ch_count);
            if s.is_channel_visible(track, s.selected_channel) {
                order.push(s.selected_channel);
            }
            for ch in 0..ch_count {
                if ch != s.selected_channel && s.is_channel_visible(track, ch) {
                    order.push(ch);
                }
            }
            for ch in order {
                let Some(keys) = float_keys(&track.kind, ch) else {
                    continue;
                };
                for (ki, k) in keys.iter().enumerate() {
                    let pos = Vec2::new(
                        BlueprintTimelinePanel::time_to_x(s, plot, k.time),
                        BlueprintTimelinePanel::val_to_y(s, plot, k.value),
                    );
                    if point.distance(pos) <= KEY_HIT_RADIUS {
                        return Some(KeySelection {
                            track_index: s.selected_track,
                            channel: ch,
                            key_index: ki,
                        });
                    }
                }
            }
            None
        }
    }
}

pub(super) fn nice_step(raw: f64) -> f64 {
    let raw = raw.abs().max(1e-4);
    let exp = raw.log10().floor();
    let base = 10.0_f64.powf(exp);
    let frac = raw / base;
    let step = if frac <= 1.5 {
        1.0
    } else if frac <= 3.0 {
        2.0
    } else if frac <= 7.0 {
        5.0
    } else {
        10.0
    };
    step * base
}
