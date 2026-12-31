//! 全倍率 DPI（100%–300%）字形裁切回归矩阵。
//!
//! 通过真实 `UiScene::with_shared_font` 以同一字体与 DPI 完成测量、布局与绘制，
//! 对光栅化字形墨迹边界与着色器裁剪边界做逐字校验，覆盖中/英/负小数百分号、
//! 深色与浅色主题，以及 Web 回退字体与 macOS 系统字体。
use eui::*;
use math::{Rect, Vec2};

const DPI_SCALES: [f32; 7] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
const SAMPLES: [&str; 3] = ["确定保存", "Confirm", "-12.5%"];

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
    let mut list = vec![(
        "Web CellSimsunFallback",
        FontAtlas::with_manager(web_manager),
    )];
    #[cfg(target_os = "macos")]
    {
        let mut manager = FontManager::empty();
        manager.register_system_fonts();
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
        list.push(("Native PingFang SC", FontAtlas::with_manager(manager)));
    }
    list
}

fn raster_ink_bounds(glyph: &cell_graphics::GlyphQuad, font: &FontAtlas) -> Option<Rect> {
    let (atlas_width, atlas_height) = font.texture_dimensions();
    let x0 = (glyph.uv_min.x * atlas_width as f32).round() as u32;
    let y0 = (glyph.uv_min.y * atlas_height as f32).round() as u32;
    let x1 = (glyph.uv_max.x * atlas_width as f32).round() as u32;
    let y1 = (glyph.uv_max.y * atlas_height as f32).round() as u32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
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
    min.x.is_finite().then(|| Rect::from_min_max(min, max))
}

fn check_scene_glyphs<W: Widget + 'static>(
    shared_font: SharedFontAtlas,
    dpi: f32,
    theme: &Theme,
    viewport: Vec2,
    mut widget: W,
    expected_text: &str,
    font_size: f32,
    context: &str,
    failures: &mut Vec<String>,
) {
    widget.apply_theme(theme);
    shared_font.borrow_mut().set_scale_factor(dpi);
    let mut scene = UiScene::with_shared_font(widget, shared_font.clone());
    scene.set_theme(theme.clone()).unwrap();
    let frame = scene.update(viewport, UiInput::default());
    let mut font = shared_font.borrow_mut();
    let expected = font
        .layout_text(expected_text, font_size, Vec2::ZERO, None)
        .glyphs
        .len();
    if frame.mesh.glyphs.len() < expected {
        failures.push(format!(
            "{context} lost glyphs: expected={expected} actual={}",
            frame.mesh.glyphs.len()
        ));
        return;
    }
    for (idx, g) in frame.mesh.glyphs.iter().enumerate() {
        let Some(ink) = raster_ink_bounds(g, &font) else {
            continue;
        };
        let tol = 0.05;
        if ink.min.x + tol < g.clip_min.x
            || ink.min.y + tol < g.clip_min.y
            || ink.max.x > g.clip_max.x + tol
            || ink.max.y > g.clip_max.y + tol
        {
            failures.push(format!(
                "{context} glyph[{idx}] clipped: ink=({:.2},{:.2})-({:.2},{:.2}) clip=({:.2},{:.2})-({:.2},{:.2})",
                ink.min.x,
                ink.min.y,
                ink.max.x,
                ink.max.y,
                g.clip_min.x,
                g.clip_min.y,
                g.clip_max.x,
                g.clip_max.y,
            ));
        }
    }
}

#[test]
fn core_controls_keep_glyph_ink_inside_clip_across_all_dpi_scales() {
    let viewport = Vec2::new(320.0, 120.0);
    let mut checks = 0usize;
    let mut failures = Vec::new();
    for (font_name, font) in fonts() {
        let shared = std::rc::Rc::new(std::cell::RefCell::new(font));
        for dpi in DPI_SCALES {
            for (theme_name, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
                for sample in SAMPLES {
                    let button = Button::new(sample);
                    let fs = button.style().font_size;
                    check_scene_glyphs(
                        shared.clone(),
                        dpi,
                        &theme,
                        viewport,
                        button,
                        sample,
                        fs,
                        &format!("Button font={font_name} dpi={dpi} theme={theme_name} text={sample:?}"),
                        &mut failures,
                    );
                    checks += 1;

                    let mut select = Select::new(vec![sample.into()]);
                    select.set_selected(Some(0));
                    let fs = select.style().font_size;
                    check_scene_glyphs(
                        shared.clone(),
                        dpi,
                        &theme,
                        viewport,
                        select,
                        sample,
                        fs,
                        &format!("Select font={font_name} dpi={dpi} theme={theme_name} text={sample:?}"),
                        &mut failures,
                    );
                    checks += 1;

                    let mut input = TextInput::new();
                    input.set_text(sample);
                    let fs = input.style().font_size;
                    check_scene_glyphs(
                        shared.clone(),
                        dpi,
                        &theme,
                        viewport,
                        input,
                        sample,
                        fs,
                        &format!("TextInput font={font_name} dpi={dpi} theme={theme_name} text={sample:?}"),
                        &mut failures,
                    );
                    checks += 1;

                    let checkbox = Checkbox::new(sample);
                    let fs = checkbox.style().font_size;
                    check_scene_glyphs(
                        shared.clone(),
                        dpi,
                        &theme,
                        viewport,
                        checkbox,
                        sample,
                        fs,
                        &format!("Checkbox font={font_name} dpi={dpi} theme={theme_name} text={sample:?}"),
                        &mut failures,
                    );
                    checks += 1;
                }

                let mut number = InputNumber::new();
                number.set_value(-12.5);
                number.set_suffix("%");
                number.set_format("0.0");
                let fs = number.style().font_size;
                check_scene_glyphs(
                    shared.clone(),
                    dpi,
                    &theme,
                    viewport,
                    number,
                    "-12.5%",
                    fs,
                    &format!("InputNumber font={font_name} dpi={dpi} theme={theme_name}"),
                    &mut failures,
                );
                checks += 1;
            }
        }
    }
    eprintln!("DPI_GLYPH_MATRIX checks={checks} failures={}", failures.len());
    assert!(
        failures.is_empty(),
        "{} DPI glyph clip failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
