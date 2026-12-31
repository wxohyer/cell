//! 对照保留字段的中心，检查实际文字栅格和箭头几何。
use eui::*;
use math::{Rect, Vec2};
use std::{cell::RefCell, rc::Rc};

fn fonts() -> Vec<(&'static str, FontAtlas)> {
    let mut web_manager = FontManager::empty();
    web_manager
        .register_font(
            "QA CellSimsunFallback",
            include_bytes!("../../cell_content/runtime/fonts/simsun.ttf"),
        )
        .unwrap();
    web_manager
        .register_font(
            "QA Inter fallback",
            include_bytes!("../../cell_content/runtime/fonts/inter/Inter-Regular.ttf"),
        )
        .unwrap();
    web_manager.set_default_family(
        FontRole::Ui,
        FontFamilyList::new([
            FontFamily::named("QA CellSimsunFallback"),
            FontFamily::named("QA Inter fallback"),
        ]),
    );
    let mut fonts = vec![(
        "Web CellSimsunFallback",
        FontAtlas::with_manager(web_manager),
    )];
    #[cfg(target_os = "macos")]
    {
        let mut manager = FontManager::empty();
        // Native 验收使用映射的系统字体来源；若将整个 TTC 复制为应用字体，
        // 会占用应用字体的字节预算。
        let report = manager.register_system_fonts();
        let resolution = manager.resolve_font(&FontRequest::families(FontFamilyList::new([
            FontFamily::named("PingFang SC"),
        ])));
        assert_eq!(resolution.status, FontResolutionStatus::Exact, "{report:?}");
        assert_eq!(resolution.family.as_deref(), Some("PingFang SC"));
        assert_eq!(resolution.source, Some(FontSourceKind::System));
        assert_eq!(manager.source_memory_stats().application_bytes, 0);
        manager
            .register_font(
                "QA Inter fallback",
                include_bytes!("../../cell_content/runtime/fonts/inter/Inter-Regular.ttf"),
            )
            .unwrap();
        manager.set_default_family(
            FontRole::Ui,
            FontFamilyList::new([
                FontFamily::named("PingFang SC"),
                FontFamily::named("QA Inter fallback"),
            ]),
        );
        fonts.push(("Native PingFang SC", FontAtlas::with_manager(manager)));
    }
    fonts
}

fn ink(g: &cell_graphics::GlyphQuad, font: &FontAtlas) -> Rect {
    let (w, h) = font.texture_dimensions();
    let x0 = (g.uv_min.x * w as f32).round() as u32;
    let y0 = (g.uv_min.y * h as f32).round() as u32;
    let x1 = (g.uv_max.x * w as f32).round() as u32;
    let y1 = (g.uv_max.y * h as f32).round() as u32;
    let step = Vec2::new(
        (g.max.x - g.min.x) / (x1 - x0) as f32,
        (g.max.y - g.min.y) / (y1 - y0) as f32,
    );
    let mut points = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            if font.texture_data()[(y * w + x) as usize] != 0 {
                let p = g.min + Vec2::new((x - x0) as f32 * step.x, (y - y0) as f32 * step.y);
                points.push(p);
                points.push(p + step);
            }
        }
    }
    bounds(points.into_iter()).unwrap()
}

fn bounds(points: impl Iterator<Item = Vec2>) -> Option<Rect> {
    let mut lo = Vec2::splat(f32::INFINITY);
    let mut hi = Vec2::splat(f32::NEG_INFINITY);
    for p in points {
        lo.x = lo.x.min(p.x);
        lo.y = lo.y.min(p.y);
        hi.x = hi.x.max(p.x);
        hi.y = hi.y.max(p.y);
    }
    lo.x.is_finite().then(|| Rect::from_min_max(lo, hi))
}

#[test]
fn selected_label_and_arrow_share_the_actual_field_vertical_center() {
    let mut evidence = Vec::new();
    let mut failures = Vec::new();
    for (font_name, atlas) in fonts() {
        let shared = Rc::new(RefCell::new(atlas));
        for dpi in [1., 1.25, 1.5, 1.75, 2., 2.5, 3.] {
            shared.borrow_mut().set_scale_factor(dpi);
            for light in [false, true] {
                let theme = if light { Theme::light() } else { Theme::dark() };
                #[cfg(feature = "color-picker")]
                let compact_modes = [false, true].as_slice();
                #[cfg(not(feature = "color-picker"))]
                let compact_modes = [false].as_slice();
                for &compact in compact_modes {
                    #[cfg_attr(not(feature = "color-picker"), allow(unused_mut))]
                    let mut compact_style: Option<SelectStyle> = None;
                    #[cfg(feature = "color-picker")]
                    if compact {
                        let mut picker = ColorPicker::new();
                        picker.apply_theme(&theme);
                        picker.visit_all_children(&mut |child| {
                            if let Some(select) = child.as_any().downcast_ref::<Select>() {
                                compact_style = Some(select.style().clone());
                            }
                        });
                    }
                    for (index, label) in ["HEX", "RGB", "HSB"].into_iter().enumerate() {
                        for open in [false, true] {
                            let mut select = Select::from_options(vec![
                                SelectOption::new("hex", "HEX"),
                                SelectOption::new("rgb", "RGB"),
                                SelectOption::new("hsb", "HSB"),
                            ]);
                            select.apply_theme(&theme);
                            if let Some(style) = &compact_style {
                                *select.style_mut() = style.clone();
                            }
                            select.set_selected(Some(index));
                            select.set_open(open);
                            let style = select.style().clone();
                            let id = select.id();
                            let size = if compact {
                                Vec2::new(52., 24.)
                            } else {
                                Vec2::new(160., 32.)
                            };
                            let mut runtime =
                                UiRuntime::new(UiScene::with_shared_font(select, shared.clone()));
                            runtime.set_theme(theme.clone()).unwrap();
                            let frame = runtime.update(size);
                            let field = runtime.scene().with_widget(id, |w| w.bounds()).unwrap();
                            let center = (field.min.y + field.max.y) * 0.5;
                            let mut font = shared.borrow_mut();
                            let count = font
                                .layout_text(label, style.font_size, Vec2::ZERO, None)
                                .glyphs
                                .len();
                            let label_ink =
                                bounds(frame.mesh.glyphs.iter().take(count).flat_map(|g| {
                                    let r = ink(g, &font);
                                    [r.min, r.max]
                                }))
                                .expect("label raster");
                            let action_left = field.max.x - style.action_width;
                            let arrow_glyph = frame.mesh.glyphs.iter().skip(count).find(|g| {
                                g.color == style.icon_color
                                    && g.max.x >= action_left
                                    && g.min.x <= field.max.x + 2.
                                    && g.max.y >= field.min.y - 2.
                                    && g.min.y <= field.max.y + 2.
                            });
                            let arrow_bounds = arrow_glyph.map(|g| ink(g, &font)).or_else(|| {
                                bounds(
                                    frame
                                        .mesh
                                        .vertices
                                        .iter()
                                        .filter(|v| {
                                            v.color == style.icon_color
                                                && v.pos.x >= action_left - 2.
                                                && v.pos.x <= field.max.x + 2.
                                                && v.pos.y >= field.min.y - 2.
                                                && v.pos.y <= field.max.y + 2.
                                        })
                                        .map(|v| v.pos),
                                )
                            });
                            let arrow_present = arrow_bounds.is_some();
                            let arrow_ink = arrow_bounds.unwrap_or(Rect::from_min_max(
                                Vec2::new(field.max.x, center),
                                Vec2::new(field.max.x, center),
                            ));
                            let label_y = (label_ink.min.y + label_ink.max.y) * 0.5;
                            let arrow_y = (arrow_ink.min.y + arrow_ink.max.y) * 0.5;
                            let ok = arrow_present
                                && (label_y - center).abs() <= 0.5 / dpi
                                && (arrow_y - center).abs() <= 0.5 / dpi
                                && (label_y - arrow_y).abs() <= 0.75 / dpi;
                            evidence.push(serde_json::json!({"font":font_name,"dpi":dpi,"light":light,"compact":compact,"open":open,"label":label,"field_center_y":center,"label_center_y":label_y,"arrow_center_y":arrow_y,"label_offset":label_y-center,"arrow_offset":arrow_y-center,"arrow_present":arrow_present,"label_arrow_delta":label_y-arrow_y,"label_ink":[label_ink.min.y,label_ink.max.y],"arrow_ink":[arrow_ink.min.y,arrow_ink.max.y],"passed":ok}));
                            if !ok {
                                failures.push(format!("font={font_name} dpi={dpi} compact={compact} light={light} open={open} label={label} field_center={center} label_center={label_y} arrow_center={arrow_y} arrow_present={arrow_present}"));
                            }
                        }
                    }
                }
            }
        }
    }
    if let Ok(path) = std::env::var("SELECT_ALIGNMENT_EVIDENCE") {
        std::fs::write(path, serde_json::to_vec_pretty(&evidence).unwrap()).unwrap();
    }
    eprintln!(
        "SELECT_ALIGNMENT cases={} failures={}",
        evidence.len(),
        failures.len()
    );
    assert!(
        failures.is_empty(),
        "{}",
        failures
            .iter()
            .take(24)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
