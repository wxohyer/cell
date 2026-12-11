//! Parse production shaders on the actual backend; wasm tests use browser WGSL validation.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

async fn validate_shaders() {
    let descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    #[cfg(target_arch = "wasm32")]
    let descriptor = wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..descriptor
    };
    let instance = wgpu::Instance::new(descriptor);
    let adapter = instance
        .request_adapter(&Default::default())
        .await
        .expect("GPU adapter");
    let (device, _) = adapter
        .request_device(&Default::default())
        .await
        .expect("GPU device");
    let scene = render::three_d::static_preview_shader_source(false);
    let shadow_scene = render::three_d::static_preview_shader_source(true);
    let tonemap = render::three_d::tonemap_shader_source();
    let sources = [
        ("render.ui.shader", include_str!("../src/shaders/ui.wgsl")),
        (
            "render.ui.post_process.liquify.shader",
            include_str!("../src/shaders/ui_liquify.wgsl"),
        ),
        ("render.scene.shader", scene.as_str()),
        ("render.scene.display.shader", tonemap.as_str()),
        ("render.scene.shadow.shader", shadow_scene.as_str()),
    ];
    let sources = sources.into_iter();
    #[cfg(feature = "pathtrace")]
    let sources = sources.chain(render::pathtrace::shader_sources());
    for (label, code) in sources {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(code.into()),
        });
        let info = module.get_compilation_info().await;
        let errors: Vec<_> = info
            .messages
            .iter()
            .filter(|m| m.message_type == wgpu::CompilationMessageType::Error)
            .collect();
        assert!(errors.is_empty(), "{label}: {errors:?}");
        assert!(
            scope.pop().await.is_none(),
            "{label}: backend shader validation failed"
        );
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn production_shaders_pass_backend_validation() {
    pollster::block_on(validate_shaders());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn production_shaders_pass_browser_validation() {
    validate_shaders().await;
}
