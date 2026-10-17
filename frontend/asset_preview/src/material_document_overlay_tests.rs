use super::*;

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn author_parameters_status_is_eligible_during_texture_wait_and_retires_without_saved_fallback() {
    let (saved, proof, lease) = crate::material_overlay::author_tests::fixture(true);
    let anchor = proof.anchor();
    let before = anchor.material().as_ref().clone();
    let mut ui = DeclarativeUi::new_with_theme(
        "<VBox/>",
        "",
        &eui::WidgetFactoryRegistry::new(),
        Default::default(),
        eui::Theme::default(),
        eui::FontAtlas::default(),
    )
    .unwrap();
    let (_, mut document) = MaterialDocument::new();
    document.target_asset = Some(anchor.key().asset);
    document.data = Some(Arc::new(MaterialPreviewData {
        material: saved,
        model: None,
    }));
    document.set_material_source(
        lease,
        Ok(MaterialPreviewInput {
            source: MaterialPreviewSource::AuthorParameters(anchor.clone()),
            model: None,
        }),
    );
    document.set_material_overlay(lease, Ok(None));
    document.set_author_feedback(Some("完整纹理读取暂忙，等待任务唤醒".into()));
    let status = document.preview_source_status();
    assert!(status.eligible);
    assert_eq!(status.kind, MaterialPreviewSourceKind::AuthorParameters);
    assert_eq!(
        status.version.unwrap().author_revision,
        anchor.key().author_revision
    );
    document.refresh_source_message(&mut ui);
    assert!(document.message.contains("作者基础参数 · 贴图准备中"));
    assert!(document.message.contains("仅显示基础 PBR 参数"));
    assert!(!document.message.contains("保存版本"));
    document.set_material_source(
        lease,
        Ok(MaterialPreviewInput {
            source: MaterialPreviewSource::Author(proof.clone()),
            model: None,
        }),
    );
    assert_eq!(
        document.preview_source_status().kind,
        MaterialPreviewSourceKind::Author
    );
    assert!(document.preview_source_status().eligible);
    document.set_material_overlay(
        MaterialPreviewLease {
            view_generation: lease.view_generation + 1,
            ..lease
        },
        Ok(None),
    );
    assert!(!document.preview_source_status().eligible);
    document.set_material_source(lease, Err("author root permission retired".into()));
    document.set_material_overlay(lease, Ok(None));
    assert!(!document.preview_source_status().eligible);
    assert!(matches!(document.effective_input(), Err(_)));
    assert!(
        document.data.is_some(),
        "a saved cache cannot become fallback authority"
    );
    assert_eq!(anchor.material().as_ref(), &before);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires isolated actual Metal execution"]
fn gpu_resource_completion_refreshes_document_status_without_input_and_then_idles() {
    let context = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        assert_eq!(adapter.get_info().backend, wgpu::Backend::Metal);
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        render::RenderContext::new(instance, device, queue, None, None)
    });
    let scope = context
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui = DeclarativeUi::new_with_theme(
        "<VBox/>",
        "",
        &eui::WidgetFactoryRegistry::new(),
        Default::default(),
        eui::Theme::default(),
        eui::FontAtlas::default(),
    )
    .unwrap();
    let (root, mut document) = MaterialDocument::new();
    let mount = ui.runtime().scene().root().id();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(mount, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::FrameContainer>()
                .unwrap()
                .set_content(root)
        })
        .unwrap();
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(480., 360.), eui::UiInput::default());
    let (_, proof, lease) = crate::material_overlay::author_tests::fixture(true);
    document.active = true;
    document.set_material_source(
        lease,
        Ok(MaterialPreviewInput {
            source: MaterialPreviewSource::Author(proof.clone()),
            model: None,
        }),
    );
    document.set_material_overlay(lease, Ok(None));
    document.flush_feedback(&mut ui);
    let mut renderer =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut saw_pending = false;
    let mut saw_completion = false;
    crate::preview_resource_frame::settle(&context, renderer.external_images_mut(), |frame| {
        let was_pending = document.preview.resources_pending();
        document.encode(&ui, frame);
        assert!(
            document.render_error.is_none(),
            "{:?}",
            document.render_error
        );
        let pending = document.preview.resources_pending();
        if pending {
            saw_pending = true;
        }
        if was_pending && !pending {
            assert!(
                document.feedback_pending(),
                "GPU completion must wake status publication"
            );
            saw_completion = true;
        }
        document.flush_feedback(&mut ui);
        assert_eq!(document.message.contains("资源准备中"), pending);
        Ok(!pending && frame.images.get(document.image()).is_some())
    });
    assert!(
        saw_pending && saw_completion,
        "exercise an actual streamed upload transition"
    );
    crate::preview_resource_frame::settle(&context, renderer.external_images_mut(), |frame| {
        document.encode(&ui, frame);
        assert!(
            !document.feedback_pending(),
            "a stable render must not sustain a redraw loop"
        );
        assert_eq!(
            document.gpu_frame_demand(),
            eui_winit::FrameDemand::default()
        );
        Ok(true)
    });
    let parameters_input = MaterialPreviewInput {
        source: MaterialPreviewSource::AuthorParameters(proof.anchor()),
        model: None,
    };
    for lease_retirement in [true, false] {
        document.active = true;
        document.set_material_source(lease, Ok(parameters_input.clone()));
        document.set_material_overlay(lease, Ok(None));
        crate::preview_resource_frame::settle(&context, renderer.external_images_mut(), |frame| {
            document.encode(&ui, frame);
            assert!(
                document.render_error.is_none(),
                "{:?}",
                document.render_error
            );
            Ok(!document.preview.resources_pending()
                && frame.images.get(document.image()).is_some())
        });
        document.active = false;
        if lease_retirement {
            document.set_material_overlay(
                MaterialPreviewLease {
                    view_generation: lease.view_generation + 1,
                    ..lease
                },
                Ok(None),
            );
        } else {
            document.set_material_source(lease, Err("author root permission retired".into()));
        }
        crate::preview_resource_frame::settle(&context, renderer.external_images_mut(), |frame| {
            document.encode(&ui, frame);
            assert!(
                frame.images.get(document.image()).is_none(),
                "retirement clears pixels even when the document is hidden"
            );
            Ok(true)
        });
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn explicit_author_document_never_falls_back_to_saved_and_rejects_other_whole_owner() {
    let (saved, proof, lease) = crate::material_overlay::author_tests::fixture(true);
    let (_, mut doc) = MaterialDocument::new();
    doc.data = Some(Arc::new(MaterialPreviewData {
        material: saved,
        model: None,
    }));
    let source = MaterialPreviewInput {
        source: MaterialPreviewSource::Author(proof.clone()),
        model: None,
    };
    doc.set_material_source(lease, Ok(source.clone()));
    assert_eq!(
        doc.preview_source_status().kind,
        MaterialPreviewSourceKind::Author
    );
    // Even without a scalar overlay, a source cannot cross an already bound view lease.
    doc.set_material_overlay(
        MaterialPreviewLease {
            view_generation: lease.view_generation + 1,
            ..lease
        },
        Ok(None),
    );
    assert!(!doc.preview_source_status().eligible);
    doc.set_material_overlay(lease, Ok(None));
    let q = crate::material_overlay::QualifiedMaterialAuthor::from_author_snapshot(&proof, lease)
        .unwrap();
    let candidate = crate::material_overlay::author_tests::candidate(&proof);
    doc.set_material_overlay(
        lease,
        Ok(Some(q.overlay_author(&candidate, proof.key()).unwrap())),
    );
    assert!(doc.preview_source_status().eligible);
    let other = Arc::new(proof.as_ref().clone());
    doc.set_material_source(
        lease,
        Ok(MaterialPreviewInput {
            source: MaterialPreviewSource::Author(other),
            model: None,
        }),
    );
    assert!(!doc.preview_source_status().eligible);
    doc.set_material_source(lease, Err("dependency permission was retired".into()));
    assert_eq!(
        doc.preview_source_status().kind,
        MaterialPreviewSourceKind::Unavailable
    );
    assert!(
        doc.data.is_some(),
        "a retained saved DTO must not become an implicit fallback"
    );
    assert_eq!(
        proof.material().model.base_parameters().unwrap(),
        candidate.parameters
    );
}
use crate::material_overlay::QualifiedMaterialAuthor;

#[test]
fn source_status_distinguishes_saved_author_draft_submitted_and_ineligible_closure() {
    let (base, author, lease) = crate::material_overlay::tests::fixture();
    let qualified = QualifiedMaterialAuthor::new(&base, &author, lease).unwrap();
    let mut candidate = crate::material_overlay::tests::candidate(&author);
    let (_, mut document) = MaterialDocument::new();
    document.data = Some(Arc::new(MaterialPreviewData {
        material: base.clone(),
        model: None,
    }));
    assert_eq!(
        document.preview_source_status().kind,
        MaterialPreviewSourceKind::Saved
    );
    for kind in [
        MaterialPreviewSourceKind::Author,
        MaterialPreviewSourceKind::Draft,
        MaterialPreviewSourceKind::Submitted,
    ] {
        candidate.kind = kind;
        candidate.generation += 1;
        document.set_material_overlay(lease, Ok(Some(qualified.overlay(&candidate).unwrap())));
        let status = document.preview_source_status();
        assert_eq!(status.kind, kind);
        assert!(status.eligible);
        assert_eq!(status.version, Some(candidate.version));
    }
    document.set_material_overlay(lease, Err("纹理闭包发生变化，等待正式作者资源加载".into()));
    let status = document.preview_source_status();
    assert_eq!(status.kind, MaterialPreviewSourceKind::Unavailable);
    assert!(!status.eligible);
    assert!(status.reason.unwrap().contains("纹理闭包"));
    document.set_material_overlay(
        MaterialPreviewLease {
            view_generation: 99,
            ..lease
        },
        Ok(Some(qualified.overlay(&candidate).unwrap())),
    );
    assert_eq!(
        document.preview_source_status().kind,
        MaterialPreviewSourceKind::Unavailable
    );
    document.set_material_overlay(lease, Ok(None));
    assert_eq!(
        document.preview_source_status().kind,
        MaterialPreviewSourceKind::Saved
    );
    assert_eq!(
        base.materials[&base.root].model.base_parameters(),
        Some(crate::material_overlay::tests::candidate(&author).parameters)
    );
}

#[test]
fn unchanged_updates_do_not_reset_terminal_render_error_or_claim_gpu_completion() {
    let (base, author, lease) = crate::material_overlay::tests::fixture();
    let qualified = QualifiedMaterialAuthor::new(&base, &author, lease).unwrap();
    let candidate = crate::material_overlay::tests::candidate(&author);
    let (_, mut document) = MaterialDocument::new();
    document.data = Some(Arc::new(MaterialPreviewData {
        material: base,
        model: None,
    }));
    let overlay = qualified.overlay(&candidate).unwrap();
    document.set_material_overlay(lease, Ok(Some(overlay.clone())));
    document.render_error = Some("unsupported render role".into());
    document.set_material_overlay(lease, Ok(Some(overlay)));
    assert!(!document.preview_source_status().eligible);
    assert_eq!(
        document.render_error.as_deref(),
        Some("unsupported render role")
    );
}

#[test]
fn successful_material_feedback_is_multiline_and_error_keeps_priority() {
    let (mut base, _author, _lease) = crate::material_overlay::tests::fixture();
    let root = base.root;
    let snapshot = Arc::make_mut(&mut base);
    let material = Arc::make_mut(snapshot.materials.get_mut(&root).unwrap());
    let cell_3d::asset::MaterialModel::Pbr { extensions, .. } = &mut material.model else {
        panic!()
    };
    extensions.transmission.factor = 1.;
    extensions.transmission.profile = cell_3d::asset::PbrTransmissionProfile::Solid;
    let before = material.clone();
    let mut ui = DeclarativeUi::new_with_theme(
        "<VBox/>",
        "",
        &eui::WidgetFactoryRegistry::new(),
        Default::default(),
        eui::Theme::default(),
        eui::FontAtlas::default(),
    )
    .unwrap();
    let (_, mut document) = MaterialDocument::new();
    document.data = Some(Arc::new(MaterialPreviewData {
        material: base.clone(),
        model: None,
    }));
    document.refresh_source_message(&mut ui);
    assert!(document.message.contains("光栅实时近似") && document.message.contains("玻璃"));
    assert!(document.message.lines().count() >= 4);
    assert!(document.message.contains("保存版本"));
    assert_eq!(base.materials[&root].as_ref(), &before);
    document.render_error = Some("Unsupported layer combination".into());
    document.refresh_source_message(&mut ui);
    assert!(document.message.contains("Unsupported layer combination"));
    assert!(!document.message.contains("实时近似"));
    assert_eq!(base.materials[&root].as_ref(), &before);
}

#[test]
fn preview_status_scrolls_both_axes_in_a_narrow_document_slot() {
    fn check(widget: &mut dyn Widget, id: WidgetId) -> usize {
        if widget.id() == id {
            let scroll = widget
                .as_any_mut()
                .downcast_mut::<eui::widgets::ScrollView>()
                .unwrap();
            assert!(scroll.allow_horizontal_scroll() && scroll.allow_vertical_scroll());
            scroll
                .content_mut()
                .unwrap()
                .as_any_mut()
                .downcast_mut::<eui::Label>()
                .unwrap()
                .set_text(
                    (0..8)
                        .map(|_| "光栅实时近似：玻璃折射与吸收，不保证透明阴影或焦散".repeat(3))
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            scroll.invalidate_content_layout();
            scroll.arrange(Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 72.)));
            assert!(scroll.vertical_scroll_range() > 0.);
            scroll.set_scroll_offset(Vec2::new(10000., 10000.));
            assert!(scroll.scroll_offset().x > 0. && scroll.scroll_offset().y > 0.);
            return 1;
        }
        let mut found = 0;
        widget.visit_children_mut(&mut |child| found += check(child, id));
        found
    }
    let (mut material, material_view) = MaterialDocument::new();
    assert_eq!(check(material.as_mut(), material_view.status_scroll), 1);
    let (mut recipe, _recipe_view) = crate::render_recipe_document::RenderRecipeDocument::new();
    // Recipe status uses the same existing scroll behavior; locate its status
    // container through its Label content, without creating a UI or renderer.
    fn recipe_scroll(widget: &mut dyn Widget) -> Option<WidgetId> {
        if let Some(scroll) = widget.as_any().downcast_ref::<eui::widgets::ScrollView>()
            && scroll
                .content()
                .is_some_and(|w| w.as_any().is::<eui::Label>())
        {
            return Some(widget.id());
        }
        let mut id = None;
        widget.visit_children_mut(&mut |child| {
            if id.is_none() {
                id = recipe_scroll(child);
            }
        });
        id
    }
    let id = recipe_scroll(recipe.as_mut()).unwrap();
    assert_eq!(check(recipe.as_mut(), id), 1);
}
