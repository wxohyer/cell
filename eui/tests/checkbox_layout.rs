//! Assert real raster ink against checkbox geometry, including fallback fonts and DPI.
use eui::*;
use math::{Rect, Vec2};
use std::{cell::RefCell, rc::Rc};

fn fonts() -> Vec<(&'static str, FontAtlas)> {
    let mut web_manager = FontManager::empty();
    web_manager
        .register_font(
            "QA CellSimsunFallback",
            include_bytes!("../assets/fonts/simsun.ttf"),
        )
        .unwrap();
    web_manager
        .register_font(
            "QA Inter fallback",
            include_bytes!("../assets/fonts/inter/Inter-Regular.ttf"),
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
        // Keep native acceptance on the mapped system source; copying a whole TTC
        // into an application font would consume the application byte budget.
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
                include_bytes!("../assets/fonts/inter/Inter-Regular.ttf"),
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
fn single_line_raster_ink_is_centered_on_the_box() {
    let mut failures = Vec::new();
    for (name, atlas) in fonts() {
        let shared = Rc::new(RefCell::new(atlas));
        for dpi in [1., 1.5, 2.] {
            shared.borrow_mut().set_scale_factor(dpi);
            for theme in [Theme::dark(), Theme::light()] {
                for label in ["Checkbox", "复选框", "Agree 同意 Ag"] {
                    let c = Checkbox::new(label);
                    let id = c.id();
                    let mut runtime = UiRuntime::new(UiScene::with_shared_font(c, shared.clone()));
                    runtime.set_theme(theme.clone()).unwrap();
                    let f = runtime.update(Vec2::new(360., 40.));
                    let field = runtime.scene().with_widget(id, |w| w.bounds()).unwrap();
                    let font = shared.borrow();
                    let r = bounds(f.mesh.glyphs.iter().flat_map(|g| {
                        let r = ink(g, &font);
                        [r.min, r.max]
                    }))
                    .unwrap();
                    let delta = ((r.min.y + r.max.y) - (field.min.y + field.max.y)) * 0.5;
                    if delta.abs() > 1.01 {
                        failures.push(format!(
                            "{name} dpi={dpi} {label}: ink={r:?} box-center={} delta={delta}",
                            (field.min.y + field.max.y) * 0.5
                        ));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
#[test]
fn constrained_layout_and_long_text_respect_the_allocated_bounds() {
    let shared = Rc::new(RefCell::new(FontAtlas::default()));
    let c = Checkbox::new("Very long 多行标签 which must not escape its allocated area");
    let id = c.id();
    let mut runtime = UiRuntime::new(UiScene::with_shared_font(c, shared));
    runtime.update(Vec2::new(100., 48.));
    let field = Rect::from_min_max(Vec2::new(10., 10.), Vec2::new(110., 58.));
    runtime
        .scene_mut()
        .with_widget_mut(id, |w| w.arrange_in_slot(field));
    runtime.scene().with_widget(id, |w| {
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        w.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert_eq!(w.bounds(), field);
        for g in mesh.glyphs {
            assert!(
                g.clip_min.x >= field.min.x
                    && g.clip_max.x <= field.max.x
                    && g.clip_min.y >= field.min.y
                    && g.clip_max.y <= field.max.y,
                "glyph shader clip escapes allocated bounds: {g:?}"
            );
        }
    });
    let mut c = Checkbox::new("Constrained");
    c.layout(Vec2::ZERO, Vec2::new(60., 24.));
    assert!(c.bounds().width() <= 60. && c.bounds().height() <= 24.);
}

#[test]
fn selected_and_mixed_mesh_use_distinct_fill_and_mark_colors() {
    for theme in [Theme::dark(), Theme::light()] {
        let mut c = Checkbox::new("");
        c.apply_theme(&theme);
        c.layout(Vec2::ZERO, Vec2::new(32., 32.));
        assert_eq!(c.style().box_size, Vec2::splat(16.));
        assert_eq!(c.style().font_size, 14.);
        assert_eq!(c.style().spacing, 8.);
        c.set_checked(true);
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        c.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(
            mesh.vertices
                .iter()
                .any(|v| v.color == theme.palette.accent),
            "selected fill"
        );
        assert!(
            mesh.vertices
                .iter()
                .any(|v| v.color == math::Color32::white()),
            "white checkmark"
        );
        c.set_indeterminate(true);
        let mut renderer = Renderer::new(&mut font, None);
        c.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(
            mesh.vertices.iter().any(|v| v.color == theme.palette.field),
            "mixed neutral box"
        );
        let mark = mesh.vertices.chunks_exact(4).find(|q| {
            q[0].color == theme.palette.accent
                && q[0].mode == -1.
                && (q[0].data[0] - 4.).abs() < 0.01
                && (q[0].data[1] - 4.).abs() < 0.01
        });
        assert!(
            mark.is_some(),
            "mixed has an 8px accent square, not selected background/checkmark"
        );
    }
}
