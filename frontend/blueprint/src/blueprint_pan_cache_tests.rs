use super::*;
use blueprint_editor::NodeTemplate;
use eui::FontAtlas;
use math::Color32;

fn graph(pairs: usize) -> Arc<BlueprintEditor> {
    let mut document = BlueprintEditor::new();
    for pair in 0..pairs {
        let position = Vec2::new(
            30. + (pair % 10) as f32 * 520.,
            40. + (pair / 10) as f32 * 260.,
        );
        let source = document.add_node(NodeTemplate::Float, position);
        let target = document.add_node(NodeTemplate::PrintString, position + Vec2::new(260., 0.));
        document.connect(source, 0, target, 1).unwrap();
    }
    Arc::new(document)
}

fn viewport() -> Rect {
    Rect::from_min_max(Vec2::splat(16.), Vec2::new(496., 304.))
}

fn paint(
    cache: &mut PanCache,
    font: &mut FontAtlas,
    document: &Arc<BlueprintEditor>,
    epoch: u64,
    selected: Option<NodeId>,
    origin: Vec2,
    scale: f32,
) -> UiMesh {
    let mut r = Renderer::new(font, None);
    assert!(cache.paint(
        &mut r,
        document,
        epoch,
        selected,
        viewport(),
        (origin, scale)
    ));
    r.into_mesh()
}

#[test]
fn two_hundred_nodes_pan_reuses_mesh_without_text_layout_or_author_changes() {
    let document = graph(100);
    let initial_positions: Vec<_> = document.nodes.iter().map(|node| node.position).collect();
    let mut font = FontAtlas::default();
    let mut cache = PanCache::default();
    paint(&mut cache, &mut font, &document, 9, None, Vec2::ZERO, 0.125);
    let layout_before = font.text_layout_cache_stats();
    let vertices = cache.mesh.vertices.clone();
    for step in 1..=24 {
        paint(
            &mut cache,
            &mut font,
            &document,
            9,
            None,
            Vec2::new(step as f32 * 8., -step as f32 * 4.),
            0.125,
        );
    }
    assert_eq!((cache.rebuilds, cache.hits), (1, 24));
    assert_eq!(font.text_layout_cache_stats(), layout_before);
    assert_eq!(
        cache.mesh.vertices, vertices,
        "source mesh must not accumulate pan deltas"
    );
    assert_eq!(
        document
            .nodes
            .iter()
            .map(|node| node.position)
            .collect::<Vec<_>>(),
        initial_positions
    );
    assert_eq!(document.connections.len(), 100);
}

#[test]
fn scalar_delivery_rebuilds_one_of_two_hundred_node_slices_and_keeps_wires() {
    let document = graph(100);
    let mut font = FontAtlas::default();
    let mut cache = PanCache::default();
    paint(&mut cache, &mut font, &document, 0, None, Vec2::ZERO, 0.125);
    assert_eq!(cache.node_rebuilds, 200);
    assert_eq!(cache.wire_rebuilds, 1);
    let mut updated = (*document).clone();
    updated.nodes[0].property = blueprint_editor::NodeProperty::Float(2.);
    paint(
        &mut cache,
        &mut font,
        &Arc::new(updated),
        0,
        None,
        Vec2::ZERO,
        0.125,
    );
    assert_eq!(cache.node_rebuilds, 201);
    assert_eq!(cache.wire_rebuilds, 1);
    assert!(!cache.mesh.vertices.is_empty());
}

#[test]
fn input_device_change_refreshes_only_its_node_mesh() {
    let mut graph = BlueprintEditor::new();
    let event = graph.add_node(NodeTemplate::InputEvent, Vec2::ZERO);
    graph.add_node(NodeTemplate::PrintString, Vec2::new(300., 0.));
    let graph = Arc::new(graph);
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let mut cache = PanCache::default();
    use cell_icons::builtin::editor::{INPUT_KEYBOARD, INPUT_MOUSE};
    let keyboard = BTreeMap::from([(event, INPUT_KEYBOARD)]);
    let mouse = BTreeMap::from([(event, INPUT_MOUSE)]);
    assert!(cache.prepare_selection_with_wires(
        &mut renderer,
        &graph,
        0,
        &[],
        1.,
        None,
        Some(&keyboard),
        None,
        None,
    ));
    assert_eq!((cache.node_rebuilds, cache.wire_rebuilds), (2, 1));
    assert!(cache.prepare_selection_with_wires(
        &mut renderer,
        &graph,
        0,
        &[],
        1.,
        None,
        Some(&mouse),
        None,
        None,
    ));
    assert_eq!((cache.node_rebuilds, cache.wire_rebuilds), (3, 1));
}

#[test]
fn variable_rename_refreshes_only_the_bound_node_meshes() {
    use blueprint_editor::{
        AuthorValue, BlueprintDefinition, NodeProperty, PinType, VariableDeclaration,
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    let variable = SequenceIdGenerator::new(875_000).generate();
    let mut graph = BlueprintEditor::new();
    graph.add_node(NodeTemplate::GetVariable, Vec2::ZERO);
    graph.add_node(NodeTemplate::SetVariable, Vec2::new(250., 0.));
    for node in &mut graph.nodes {
        node.property = NodeProperty::Variable(Some(variable));
    }
    graph.add_node(NodeTemplate::PrintString, Vec2::new(520., 0.));
    let graph = Arc::new(graph);
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let mut cache = PanCache::default();
    for (name, rebuilds) in [("Health", 3), ("MaxHealth", 5)] {
        let mut definition = BlueprintDefinition::new(SequenceIdGenerator::new(876_000).generate());
        definition.variables.push(VariableDeclaration {
            id: variable,
            name: name.into(),
            data_type: PinType::Integer,
            default: AuthorValue::Integer(0),
        });
        let titles = Arc::new(
            crate::blueprint_surface::variable_access::variable_access_titles(&definition, None),
        );
        assert!(cache.prepare_selection_with_wires(
            &mut renderer,
            &graph,
            0,
            &[],
            1.,
            None,
            None,
            Some(&titles),
            None,
        ));
        assert_eq!((cache.node_rebuilds, cache.wire_rebuilds), (rebuilds, 1));
    }
}

#[test]
fn continuous_zoom_keeps_blueprint_glyph_atlas_bounded() {
    use blueprint_editor::{NodeProperty, PinDefinition, PinDirection, PinType};

    let mut document = BlueprintEditor::new();
    for (index, (template, title)) in [
        (NodeTemplate::FunctionEntry, "带符号项"),
        (NodeTemplate::Branch, "分支"),
        (NodeTemplate::MathExpression, "比较输入"),
        (NodeTemplate::FormatText, "Format Text"),
        (NodeTemplate::SetVariable, "设置局部变量"),
        (NodeTemplate::GetVariable, "读取局部变量"),
        (NodeTemplate::Return, "带符号项"),
    ]
    .into_iter()
    .enumerate()
    {
        let id = document.add_node(template, Vec2::new(index as f32 * 250., 0.));
        let node = document.node_mut(id).unwrap();
        node.title = title.into();
        match template {
            NodeTemplate::FunctionEntry => node.dynamic_pins.push(PinDefinition::new(
                "x",
                "输入数值 x",
                PinType::Number,
                PinDirection::Output,
            )),
            NodeTemplate::Return => node.dynamic_pins.push(PinDefinition::new(
                "term",
                "执行项",
                PinType::Text,
                PinDirection::Input,
            )),
            NodeTemplate::MathExpression => node.property = NodeProperty::Text("x < 0".into()),
            _ => {}
        }
    }
    let document = Arc::new(document);
    let mut font = FontAtlas::default();
    font.set_scale_factor(2.);
    let mut cache = PanCache::default();
    let mut frame = |step: u16, font: &mut FontAtlas| {
        let t = step as f32 / 240.;
        let scale = 0.1 * (8.0_f32 / 0.1).powf(t);
        let mut renderer = Renderer::new(font, None);
        assert!(cache.prepare_selection(&mut renderer, &document, 3, &[], scale));
        assert_eq!(
            font.last_error(),
            None,
            "Blueprint glyph preparation failed at {scale:.2}× zoom"
        );
    };
    for step in 0..=240 {
        frame(step, &mut font);
    }
    let (width, height) = font.texture_dimensions();
    assert!(
        width * height <= 512 * 2048,
        "continuous Blueprint zoom grew the shared glyph atlas to {width}×{height}"
    );
    let rasterizations = font.glyph_rasterizations();
    assert!(rasterizations > 0);
    for step in (0..=240).rev().chain(0..=240) {
        frame(step, &mut font);
    }
    assert_eq!(font.glyph_rasterizations(), rasterizations);
    assert_eq!(font.texture_dimensions(), (width, height));
    assert!(!cache.mesh.glyphs.is_empty());
}

#[test]
fn glyph_atlas_capacity_rejects_partial_pan_cache_and_recovers_on_zoom() {
    let document = graph(1);
    let mut cache = PanCache::default();
    let mut font = FontAtlas::default();
    font.set_limits(eui::FontAtlasLimits {
        max_glyphs: 1,
        ..Default::default()
    })
    .unwrap();
    let mut renderer = Renderer::new(&mut font, None);
    assert!(!cache.paint(
        &mut renderer,
        &document,
        3,
        None,
        viewport(),
        (Vec2::ZERO, 1.)
    ));
    let rejected = renderer.into_mesh();
    assert!(rejected.vertices.is_empty() && rejected.glyphs.is_empty());
    assert_eq!(font.take_error(), Some(eui::FontLoadError::AtlasCapacity));

    font.trim_glyph_cache();
    font.set_limits(eui::FontAtlasLimits::default()).unwrap();
    let mut renderer = Renderer::new(&mut font, None);
    assert!(!cache.prepare_selection(&mut renderer, &document, 3, &[], 1.));
    assert!(cache.prepare_selection(&mut renderer, &document, 3, &[], 1.5));
    assert!(!cache.mesh.glyphs.is_empty());
    assert!(cache.prepare_selection(&mut renderer, &document, 3, &[], 1.5));
    assert_eq!(cache.hits, 1);
    assert_eq!(font.last_error(), None);
}

#[test]
fn pan_cache_invalidates_selection_scale_snapshot_epoch_and_font_reset() {
    let document = graph(1);
    let selected = Some(document.nodes[0].id);
    let mut font = FontAtlas::default();
    let mut cache = PanCache::default();
    paint(&mut cache, &mut font, &document, 1, None, Vec2::ZERO, 1.);
    paint(
        &mut cache,
        &mut font,
        &document,
        1,
        selected,
        Vec2::ZERO,
        1.,
    );
    assert_eq!(cache.rebuilds, 2);
    paint(
        &mut cache,
        &mut font,
        &document,
        1,
        selected,
        Vec2::ZERO,
        0.5,
    );
    assert_eq!(cache.rebuilds, 3);
    let replacement = Arc::new(document.as_ref().clone());
    paint(
        &mut cache,
        &mut font,
        &replacement,
        1,
        selected,
        Vec2::ZERO,
        0.5,
    );
    assert_eq!(cache.rebuilds, 4);
    paint(
        &mut cache,
        &mut font,
        &replacement,
        2,
        selected,
        Vec2::ZERO,
        0.5,
    );
    assert_eq!(cache.rebuilds, 5);
    assert!(font.set_scale_factor(2.));
    paint(
        &mut cache,
        &mut font,
        &replacement,
        2,
        selected,
        Vec2::ZERO,
        0.5,
    );
    assert_eq!(cache.rebuilds, 6);
    paint(
        &mut cache,
        &mut font,
        &replacement,
        2,
        selected,
        Vec2::new(6., 9.),
        0.5,
    );
    assert_eq!((cache.rebuilds, cache.hits), (6, 1));
}

#[test]
fn pan_cache_preserves_all_selection_highlights_and_reuses_them_while_panning() {
    let document = graph(1);
    let mut font = FontAtlas::default();
    let mut cache = PanCache::default();
    let a = document.nodes[0].id;
    let b = document.nodes[1].id;
    let mut renderer = Renderer::new(&mut font, None);
    assert!(cache.prepare_selection(&mut renderer, &document, 1, &[a], 1.));
    let single = cache.mesh.clone();
    assert!(cache.prepare_selection(&mut renderer, &document, 1, &[a, b], 1.));
    assert_eq!(cache.rebuilds, 2);
    assert_ne!(single.vertices, cache.mesh.vertices);
    let mesh = cache.mesh.clone();
    for step in 0..8 {
        assert!(cache.prepare_selection(&mut renderer, &document, 1, &[a, b], 1.));
        renderer
            .draw_mesh_translated_clipped(cache.mesh(), viewport(), Vec2::new(step as f32 * 6., 0.))
            .unwrap();
    }
    assert_eq!((cache.rebuilds, cache.hits), (2, 8));
    assert!(Arc::ptr_eq(&mesh, cache.mesh()));
}

#[test]
fn zero_pan_clips_every_primitive_and_offscreen_nodes_enter_without_rebuild() {
    let mut document = BlueprintEditor::new();
    let node = document.add_node(NodeTemplate::Float, Vec2::new(700., 80.));
    let document = Arc::new(document);
    let mut cache = PanCache::default();
    let mut font = FontAtlas::default();
    let first = paint(
        &mut cache,
        &mut font,
        &document,
        1,
        Some(node),
        Vec2::ZERO,
        1.,
    );
    assert!(
        !first.glyphs.is_empty(),
        "offscreen glyph geometry must survive capture"
    );
    assert!(
        first
            .vertices
            .iter()
            .all(|v| v.clip_min == viewport().min && v.clip_max == viewport().max)
    );
    assert!(
        first
            .glyphs
            .iter()
            .all(|g| g.clip_min == viewport().min && g.clip_max == viewport().max)
    );
    let moved = paint(
        &mut cache,
        &mut font,
        &document,
        1,
        Some(node),
        Vec2::new(-600., 0.),
        1.,
    );
    assert_eq!((cache.rebuilds, cache.hits), (1, 1));
    assert!(
        moved
            .glyphs
            .iter()
            .any(|g| g.min.x > viewport().min.x && g.max.x < viewport().max.x)
    );
    for (a, b) in first.vertices.iter().zip(&moved.vertices) {
        assert_eq!(b.pos, a.pos + Vec2::new(-600., 0.));
    }
}

#[test]
fn oversized_graph_fallback_does_not_append_partial_cache_geometry() {
    let document = graph(513);
    let mut font = FontAtlas::default();
    let mut cache = PanCache::default();
    let mut r = Renderer::new(&mut font, None);
    r.draw_rect(viewport(), Some(Color32::white()), None);
    assert!(!cache.paint(&mut r, &document, 1, None, viewport(), (Vec2::ZERO, 1.)));
    assert_eq!(r.into_mesh().vertices.len(), 4);
    assert_eq!(cache.rebuilds, 0);
}

#[test]
fn rejected_byte_budget_is_not_rebuilt_on_each_pan() {
    let document = graph(1);
    let mut font = FontAtlas::default();
    let mut cache = PanCache {
        byte_budget: 512,
        ..Default::default()
    };
    for origin in [Vec2::ZERO, Vec2::new(20., 40.)] {
        let before = font.text_layout_cache_stats();
        let was_rejected = cache.rejected;
        let mut r = Renderer::new(&mut font, None);
        r.draw_rect(viewport(), Some(Color32::white()), None);
        assert!(!cache.paint(&mut r, &document, 1, None, viewport(), (origin, 1.)));
        assert_eq!(r.into_mesh().vertices.len(), 4);
        assert!(cache.rejected);
        if was_rejected {
            assert_eq!(font.text_layout_cache_stats(), before);
        }
    }
    // 投影改变后重新评估，允许再次使用缓存。
    cache.byte_budget = 64 * 1024 * 1024;
    paint(&mut cache, &mut font, &document, 2, None, Vec2::ZERO, 1.);
    assert!(!cache.rejected);
    assert_eq!(cache.rebuilds, 1);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn uncached_pan_keeps_visible_port_when_the_card_has_just_left_the_viewport() {
    let document = graph(1);
    let mut font = FontAtlas::default();
    let theme = eui::Theme::light();
    let mut r = Renderer::new(&mut font, None);
    // 卡片右边在 x=10，执行引脚仍伸入从 x=16 开始的视口。
    crate::blueprint_surface::paint_uncached_graph_for_test(
        &mut r,
        &document,
        viewport(),
        None,
        (Vec2::new(-520., 0.), 1.),
        &theme,
    );
    let ink = crate::blueprint_theme::BlueprintTypePalette::light()
        .color(blueprint_editor::PinType::Flow);
    assert!(
        r.into_mesh()
            .vertices
            .iter()
            .any(|v| v.color == ink && v.pos.x >= viewport().min.x)
    );
}

#[cfg(not(target_arch = "wasm32"))]
mod gpu {
    use super::*;
    use std::time::Duration;

    const WIDTH: u32 = 512;
    const HEIGHT: u32 = 320;
    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

    async fn pixels(
        ctx: &render::RenderContext<'_>,
        font: &eui::SharedFontAtlas,
        mesh: &UiMesh,
    ) -> Vec<u8> {
        let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut gpu = render::UiMeshRenderer::new_with_format(ctx, FORMAT);
        gpu.update_viewport(ctx, WIDTH, HEIGHT);
        gpu.update_font_atlas(ctx, font);
        gpu.upload_mesh(ctx, mesh);
        let extent = wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        };
        let target = ctx.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("Blueprint cached versus uncached"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("Blueprint cache pixel comparison"),
            size: u64::from(WIDTH * HEIGHT * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        gpu.encode_to_view_with_grid(
            &mut encoder,
            &target.create_view(&Default::default()),
            wgpu::Color::BLACK,
            None,
        );
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(WIDTH * 4),
                    rows_per_image: Some(HEIGHT),
                },
            },
            extent,
        );
        ctx.queue().submit(Some(encoder.finish()));
        let (tx, rx) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
        ctx.device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(20)),
            })
            .unwrap();
        rx.recv_timeout(Duration::from_secs(20)).unwrap().unwrap();
        let rgba = buffer
            .slice(..)
            .get_mapped_range()
            .expect("GPU readback range must be mapped")
            .to_vec();
        buffer.unmap();
        assert!(validation.pop().await.is_none(), "GPU validation failed");
        rgba
    }

    #[test]
    #[ignore = "requires an available GPU; compares real cached and uncached pixels"]
    fn blueprint_pan_cache_gpu_matches_uncached_when_offscreen_content_enters() {
        pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .unwrap();
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: wgpu::Limits::downlevel_defaults()
                        .using_resolution(adapter.limits()),
                    ..Default::default()
                })
                .await
                .unwrap();
            let ctx = render::RenderContext::new(instance, device, queue, None, None);
            let font = FontAtlas::default_shared();
            let document = graph(2);
            let selected = Some(document.nodes[2].id);
            let mut cache = PanCache::default();
            for theme in [eui::Theme::dark(), eui::Theme::light()] {
                cache.set_colors(crate::blueprint_theme::CanvasColors::from_theme(&theme));
                for scale in [1., 0.5] {
                    for origin in [
                        Vec2::ZERO,
                        Vec2::new(-520. * scale, 0.),
                        Vec2::new(40., 24.),
                    ] {
                        let actual = paint(
                            &mut cache,
                            &mut font.borrow_mut(),
                            &document,
                            1,
                            selected,
                            origin,
                            scale,
                        );
                        let expected = {
                            let mut atlas = font.borrow_mut();
                            let mut r = Renderer::new(&mut atlas, None);
                            crate::blueprint_surface::paint_uncached_graph_for_test(
                                &mut r,
                                &document,
                                viewport(),
                                selected,
                                (origin, scale),
                                &theme,
                            );
                            r.into_mesh()
                        };
                        let actual = pixels(&ctx, &font, &actual).await;
                        let expected = pixels(&ctx, &font, &expected).await;
                        let differing = actual
                            .iter()
                            .zip(&expected)
                            .filter(|(a, b)| a.abs_diff(**b) > 2)
                            .count();
                        assert!(
                            differing < 100,
                            "cached and uncached differ at {differing} channels; origin={origin:?}, scale={scale}, theme={:?}",
                            theme.mode
                        );
                        for y in 0..HEIGHT {
                            for x in 0..WIDTH {
                                if !(16..496).contains(&x) || !(16..304).contains(&y) {
                                    let pixel = ((y * WIDTH + x) * 4) as usize;
                                    assert_eq!(
                                        &actual[pixel..pixel + 3],
                                        &[0, 0, 0],
                                        "viewport clip leaked at {x}, {y}"
                                    );
                                }
                            }
                        }
                        assert!(
                            actual
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .any(|pixel| pixel[0] > 40 && pixel[1] > 40),
                            "comparison must render visible graph content"
                        );
                    }
                }
            }
            assert_eq!((cache.rebuilds, cache.hits), (4, 8));
        });
    }
}
