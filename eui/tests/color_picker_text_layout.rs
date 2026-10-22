//! Inspect the actual retained glyph quads and shader clips produced by the
//! composed controls. A fixed control-height assertion cannot detect lost ink.
use eui::*;
use math::{Rect, Vec2};

fn web_font() -> FontAtlas {
    let mut manager = FontManager::empty();
    manager
        .register_font(
            "QA CellSimsunFallback",
            include_bytes!("../assets/fonts/simsun.ttf"),
        )
        .unwrap();
    manager
        .register_font(
            "QA Inter fallback",
            include_bytes!("../assets/fonts/inter/Inter-Regular.ttf"),
        )
        .unwrap();
    manager.set_default_family(
        FontRole::Ui,
        FontFamilyList::new([
            FontFamily::named("QA CellSimsunFallback"),
            FontFamily::named("QA Inter fallback"),
        ]),
    );
    FontAtlas::with_manager(manager)
}

#[cfg(target_os = "macos")]
fn native_font() -> FontAtlas {
    let mut catalog = fontdb::Database::new();
    catalog.load_system_fonts();
    let face = catalog
        .faces()
        .find(|face| {
            face.families.iter().any(|(name, _)| name == "PingFang SC")
                && face.weight.0 == 400
                && face.style == fontdb::Style::Normal
        })
        .expect("Native text acceptance requires the actual PingFang SC regular face")
        .id;
    let mut manager = FontManager::empty();
    catalog
        .with_face_data(face, |bytes, index| {
            manager
                .register_font_collection_face("QA PingFang SC", bytes, index)
                .unwrap();
        })
        .unwrap();
    manager
        .register_font(
            "QA Inter fallback",
            include_bytes!("../assets/fonts/inter/Inter-Regular.ttf"),
        )
        .unwrap();
    manager.set_default_family(
        FontRole::Ui,
        FontFamilyList::new([
            FontFamily::named("QA PingFang SC"),
            FontFamily::named("QA Inter fallback"),
        ]),
    );
    FontAtlas::with_manager(manager)
}

fn display_number(number: &InputNumber) -> String {
    let numeric = if number.format().is_some_and(|f| f.contains('.')) {
        let value = format!("{:.2}", number.value());
        value.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        format!("{:.0}", number.value())
    };
    format!("{numeric}{}", number.suffix())
}

fn raster_ink_bounds(glyph: &cell_graphics::GlyphQuad, font: &FontAtlas) -> Rect {
    let (atlas_width, atlas_height) = font.texture_dimensions();
    let x0 = (glyph.uv_min.x * atlas_width as f32).round() as u32;
    let y0 = (glyph.uv_min.y * atlas_height as f32).round() as u32;
    let x1 = (glyph.uv_max.x * atlas_width as f32).round() as u32;
    let y1 = (glyph.uv_max.y * atlas_height as f32).round() as u32;
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    let texel_size = Vec2::new(
        (glyph.max.x - glyph.min.x) / (x1 - x0) as f32,
        (glyph.max.y - glyph.min.y) / (y1 - y0) as f32,
    );
    for y in y0..y1 {
        for x in x0..x1 {
            if font.texture_data()[(y * atlas_width + x) as usize] == 0 {
                continue;
            }
            let lo = glyph.min
                + Vec2::new(
                    (x - x0) as f32 * texel_size.x,
                    (y - y0) as f32 * texel_size.y,
                );
            let hi = lo + texel_size;
            min.x = min.x.min(lo.x);
            min.y = min.y.min(lo.y);
            max.x = max.x.max(hi.x);
            max.y = max.y.max(hi.y);
        }
    }
    assert!(
        min.x.is_finite(),
        "visible character must have nonzero raster ink"
    );
    Rect::from_min_max(min, max)
}

#[test]
fn composed_color_fields_preserve_every_glyph_inside_real_shader_clips() {
    let mut fonts = vec![("Web CellSimsunFallback", web_font())];
    #[cfg(target_os = "macos")]
    fonts.push(("Native PingFang SC", native_font()));
    let mut failures = Vec::new();
    let mut evidence = Vec::new();
    let mut checks = 0;
    for (font_name, mut font) in fonts {
        for dpi in [1., 1.25, 1.5, 2.] {
            font.set_scale_factor(dpi);
            for inline in [false, true] {
                for light in [false, true] {
                    for width in [258., 240.] {
                        for (format, hovered) in ["hex", "rgb", "hsb", "gradient"]
                            .into_iter()
                            .flat_map(|format| [false, true].map(move |hovered| (format, hovered)))
                        {
                            let mut picker = ColorPicker::new();
                            picker.set_inline_palette(inline);
                            picker.apply_theme(&if light { Theme::light() } else { Theme::dark() });
                            picker.set_format(match format {
                                "rgb" => ColorFormat::Rgb,
                                "hsb" => ColorFormat::Hsb,
                                _ => ColorFormat::Hex,
                            });
                            if format == "gradient" {
                                picker.set_mode(ColorPickerMode::Both);
                                picker
                                    .set_css_value(
                                        "linear-gradient(359.99deg, #FFFFFF 0%, #FFFFFF 100%)",
                                    )
                                    .unwrap();
                            }
                            let height = picker.preferred_size().y;
                            picker.layout(
                                Vec2::ZERO,
                                if inline {
                                    Vec2::new(width, height)
                                } else {
                                    picker.preferred_size()
                                },
                            );
                            picker.set_open(true);
                            let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::new(width, 800.));
                            picker.prepare_overlay(viewport);
                            // The numeric maximum strings exercise the actual field bounds,
                            // suffix, spinner, font and clip; parent editing is tested elsewhere.
                            let mut index = 0;
                            picker.visit_children_mut(&mut |child| {
                                if let Some(number) =
                                    child.as_any_mut().downcast_mut::<InputNumber>()
                                {
                                    let value = if format == "rgb" && index < 3 {
                                        255.
                                    } else if format == "hsb" && index == 0 {
                                        360.
                                    } else if number.suffix() == "°" {
                                        359.99
                                    } else {
                                        100.
                                    };
                                    number.set_value(value);
                                    if hovered {
                                        let bounds = number.bounds();
                                        number.update_interaction(EventState {
                                            pointer: Some(eui::widgets::widget::PointerState {
                                                position: Vec2::new(
                                                    bounds.max.x - 4.,
                                                    bounds.min.y + bounds.height() * 0.25,
                                                ),
                                                ..Default::default()
                                            }),
                                            ..Default::default()
                                        });
                                    }
                                    index += 1;
                                } else if let Some(text) =
                                    child.as_any_mut().downcast_mut::<TextInput>()
                                {
                                    text.set_text_silent("FFFFFF");
                                }
                            });
                            picker.visit_children(&mut |child| {
                                let (text, size) = if let Some(number) = child.as_any().downcast_ref::<InputNumber>() {
                                    (display_number(number), number.style().font_size)
                                } else if let Some(input) = child.as_any().downcast_ref::<TextInput>() {
                                    (input.text().to_owned(), input.style().font_size)
                                } else {
                                    return;
                                };
                                let expected = font.layout_text(&text, size, Vec2::ZERO, None).glyphs.len();
                                let mut renderer = Renderer::new(&mut font, None);
                                renderer.push_clip(viewport);
                                child.render(&mut renderer);
                                let mesh = renderer.into_mesh();
                                checks += 1;
                                let ink = mesh.glyphs.iter().map(|g| raster_ink_bounds(g, &font)).collect::<Vec<_>>();
                                let clipped = expected != mesh.glyphs.len() || mesh.glyphs.iter().zip(&ink).any(|(g, ink)| {
                                    ink.min.x + 0.01 < g.clip_min.x || ink.min.y + 0.01 < g.clip_min.y
                                        || ink.max.x > g.clip_max.x + 0.01 || ink.max.y > g.clip_max.y + 0.01
                                });
                                let bounds = child.bounds();
                                let glyphs = mesh.glyphs.iter().zip(&ink).map(|(g, ink)| serde_json::json!({
                                    "ink_min": [ink.min.x, ink.min.y],
                                    "ink_max": [ink.max.x, ink.max.y],
                                    "clip_min": [g.clip_min.x, g.clip_min.y],
                                    "clip_max": [g.clip_max.x, g.clip_max.y],
                                    "clipped_left": (g.clip_min.x - ink.min.x).max(0.),
                                    "clipped_top": (g.clip_min.y - ink.min.y).max(0.),
                                    "clipped_right": (ink.max.x - g.clip_max.x).max(0.),
                                    "clipped_bottom": (ink.max.y - g.clip_max.y).max(0.)
                                })).collect::<Vec<_>>();
                                evidence.push(serde_json::json!({
                                    "font": font_name, "dpi": dpi, "inline": inline,
                                    "light": light, "viewport_width": width, "format": format, "hovered": hovered,
                                    "text": text, "font_size": size,
                                    "field_min": [bounds.min.x, bounds.min.y],
                                    "field_max": [bounds.max.x, bounds.max.y],
                                    "expected_glyphs": expected, "actual_glyphs": mesh.glyphs.len(),
                                    "clipped": clipped, "glyphs": glyphs
                                }));
                                if clipped {
                                    failures.push(format!(
                                        "font={font_name} dpi={dpi} inline={inline} light={light} width={width} hovered={hovered} format={format} text={text:?} field={bounds:?} expected_glyphs={expected} actual={}",
                                        mesh.glyphs.len()
                                    ));
                                }
                            });
                        }
                    }
                }
            }
        }
    }
    if let Ok(path) = std::env::var("COLOR_PICKER_TEXT_EVIDENCE") {
        std::fs::write(path, serde_json::to_vec_pretty(&evidence).unwrap()).unwrap();
    }
    for name in ["Web CellSimsunFallback", "Native PingFang SC"] {
        eprintln!(
            "COLOR_PICKER_TEXT_FONT font={name} failures={}",
            evidence
                .iter()
                .filter(|v| v["font"] == name && v["clipped"] == true)
                .count()
        );
    }
    eprintln!(
        "COLOR_PICKER_TEXT checks={checks} failures={}",
        failures.len()
    );
    assert!(
        failures.is_empty(),
        "{} field cases lose glyph ink:\n{}",
        failures.len(),
        failures
            .iter()
            .take(32)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn runtime_font_scope_keeps_maximum_color_field_ink_visible() {
    use std::{cell::RefCell, rc::Rc};
    let mut fonts = vec![("Web CellSimsunFallback", web_font())];
    #[cfg(target_os = "macos")]
    fonts.push(("Native PingFang SC", native_font()));
    let mut failures = Vec::new();
    let mut checks = 0;
    for (font_name, atlas) in fonts {
        let shared = Rc::new(RefCell::new(atlas));
        for dpi in [1., 1.25, 1.5, 2.] {
            shared.borrow_mut().set_scale_factor(dpi);
            for inline in [false, true] {
                for light in [false, true] {
                    for width in [258., 240.] {
                        for format in ["hex", "rgb", "hsb", "gradient"] {
                            let mut picker = ColorPicker::new();
                            picker.set_inline_palette(inline);
                            picker.apply_theme(&if light { Theme::light() } else { Theme::dark() });
                            picker.set_format(match format {
                                "rgb" => ColorFormat::Rgb,
                                "hsb" => ColorFormat::Hsb,
                                _ => ColorFormat::Hex,
                            });
                            if format == "gradient" {
                                picker.set_mode(ColorPickerMode::Both);
                                picker
                                    .set_css_value(
                                        "linear-gradient(359.99deg, #FFFFFF 0%, #FFFFFF 100%)",
                                    )
                                    .unwrap();
                            }
                            picker.set_open(true);
                            let id = picker.id();
                            let mut root = VBox::new();
                            root.push(picker);
                            let mut runtime =
                                UiRuntime::new(UiScene::with_shared_font(root, shared.clone()));
                            let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::new(width, 800.));
                            runtime
                                .set_theme(if light { Theme::light() } else { Theme::dark() })
                                .unwrap();
                            // This is the production measurement/arrangement entrance;
                            // readable widths resolve through this Scene's actual atlas.
                            runtime.update(viewport.size());
                            runtime.scene_mut().with_widget_mut_preserving_structure(
                                id,
                                |widget| {
                                    let picker =
                                        widget.as_any_mut().downcast_mut::<ColorPicker>().unwrap();
                                    let mut index = 0;
                                    picker.visit_children_mut(&mut |child| {
                                        if let Some(number) =
                                            child.as_any_mut().downcast_mut::<InputNumber>()
                                        {
                                            number.set_value(if format == "rgb" && index < 3 {
                                                255.
                                            } else if format == "hsb" && index == 0 {
                                                360.
                                            } else if number.suffix() == "°" {
                                                359.99
                                            } else {
                                                100.
                                            });
                                            index += 1;
                                        } else if let Some(input) =
                                            child.as_any_mut().downcast_mut::<TextInput>()
                                        {
                                            input.set_text_silent("FFFFFF");
                                        }
                                    });
                                },
                            );
                            runtime.scene().with_widget(id, |widget| {
                                widget.visit_children(&mut |child| {
                                    let (text, size) = if let Some(number) = child.as_any().downcast_ref::<InputNumber>() {(display_number(number), number.style().font_size)}
                                        else if let Some(input) = child.as_any().downcast_ref::<TextInput>() {(input.text().to_owned(), input.style().font_size)} else {return;};
                                    let mut font = shared.borrow_mut();
                                    let expected = font.layout_text(&text, size, Vec2::ZERO, None).glyphs.len();
                                    let mut renderer = Renderer::new(&mut font, None);
                                    renderer.push_clip(viewport);
                                    child.render(&mut renderer);
                                    let mesh = renderer.into_mesh();
                                    checks += 1;
                                    let clipped = mesh.glyphs.len() != expected || mesh.glyphs.iter().any(|g| {
                                        let ink = raster_ink_bounds(g, &font);
                                        ink.min.x + 0.01 < g.clip_min.x || ink.min.y + 0.01 < g.clip_min.y || ink.max.x > g.clip_max.x + 0.01 || ink.max.y > g.clip_max.y + 0.01
                                    });
                                    if clipped {failures.push(format!("runtime font={font_name} dpi={dpi} inline={inline} light={light} width={width} format={format} text={text:?} bounds={:?}", child.bounds()));}
                                });
                            });
                        }
                    }
                }
            }
        }
    }
    eprintln!(
        "COLOR_PICKER_RUNTIME_TEXT checks={checks} failures={}",
        failures.len()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn color_value_edits_reuse_wrapped_field_layout() {
    for inline in [false, true] {
        for width in [258., 240.] {
            let mut picker = ColorPicker::new();
            picker.set_inline_palette(inline);
            picker.set_format(ColorFormat::Rgb);
            picker.set_open(true);
            let id = picker.id();
            let mut root = VBox::new();
            root.push(picker);
            let mut runtime = UiRuntime::new(UiScene::with_font(root, web_font()));
            let size = Vec2::new(width, 800.);
            runtime.update(size);
            runtime.update(size);
            let fields = |runtime: &UiRuntime| {
                runtime
                    .scene()
                    .with_widget(id, |picker| {
                        let mut fields = Vec::new();
                        picker.visit_children(&mut |child| {
                            if child.as_any().is::<InputNumber>() {
                                fields.push((child.id(), child.bounds()));
                            }
                        });
                        fields
                    })
                    .unwrap()
            };
            let before = fields(&runtime);
            let green = before[1].0;
            runtime.perform_semantics_action(SemanticsActionRequest {
                target: green,
                action: SemanticsAction::SetValue("127".into()),
            });
            let changed = runtime.update(size);
            assert_eq!(fields(&runtime), before);
            assert_eq!(
                changed.timings.layout_passes, 0,
                "inline={inline} width={width}"
            );
            assert!(
                changed
                    .actions
                    .iter()
                    .any(|a| a.source == id && a.kind == UiActionKind::ValueChanged)
            );
        }
    }
}
