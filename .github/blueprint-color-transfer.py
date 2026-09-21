"""Preserve host blend space, with typed decoding of opaque sRGB-encoded intermediates.

This supersedes the first candidate's fixed sRGB target: that removes double
encoding, but changes the alpha blending space relative to a plain Unorm host.
"""
from pathlib import Path
import runpy

helper = runpy.run_path('.github/blueprint-color-fix.py')
helper['BASE_BLOBS'].update({
    'render/src/ui/mesh_renderer.rs': 'a25bb195bb91301fe1de3cac53f2b5226ae1a94f',
    'render/src/ui/external_image.rs': 'f61df5338856eb4f0f46d563fce6fdb52ff23858',
    'render/src/shaders/ui.wgsl': '1ab3ccaa92584714f69d921633627828c870e8de',
    'render/src/shaders/ui_grid.wgsl': '922ff599469b2c4a92bb7ded61e43293a542b82a',
    'render/tests/external_image_composition.rs': 'fd2db4b55ec98882f4b4e653fb576bf6f69dd59a',
})
read, replace = helper['read'], helper['replace']

p = 'render/src/ui/external_image.rs'
s = read(p)
s = replace(s, '//! sampling contract. HDR lighting must be tone-mapped by the producer before UI composition.', '''//! sampling contract. An explicitly tagged opaque sRGB-encoded Unorm producer is
//! decoded by the consumer before tint/output; it is never inferred from format alone.
//! HDR lighting must be tone-mapped by the producer before UI composition.''')
s = replace(s, '#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub struct ExternalImageLimits', '''/// Color representation returned by the underlying texture fetch. Most producers
/// use linear premultiplied values (including hardware-decoded sRGB textures).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExternalImageEncoding {
    #[default]
    LinearPremultiplied,
    /// Display-encoded RGB in an RGBA/BGRA Unorm texture with alpha=1 everywhere.
    /// This narrow path preserves an opaque UI layer's gamma-space blending when
    /// the final target uses shader sRGB encoding. Not for transparent producers.
    SrgbEncodedOpaque,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExternalImageLimits''')
s = replace(s, '    format: wgpu::TextureFormat,\n    estimated_bytes:', '    format: wgpu::TextureFormat,\n    encoding: ExternalImageEncoding,\n    estimated_bytes:')
s = replace(s, '    pub fn estimated_bytes(&self) -> u64 {', '''    pub fn encoding(&self) -> ExternalImageEncoding {
        self.encoding
    }

    pub fn estimated_bytes(&self) -> u64 {''')
s = replace(s, '''        let estimated_bytes = checked_size(width, height, format, self.limits.max_dimension)?;''', '''        self.create_target_with_encoding(id, width, height, format, ExternalImageEncoding::LinearPremultiplied)
    }

    /// Explicit producer representation. Legacy create/register calls remain linear;
    /// tagged opaque UI targets are decoded at draw time, including late replacements.
    pub fn create_target_with_encoding(
        &mut self,
        id: ExternalImageId,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        encoding: ExternalImageEncoding,
    ) -> Result<Arc<ExternalImageTarget>, ExternalImageError> {
        if encoding == ExternalImageEncoding::SrgbEncodedOpaque
            && !matches!(format, wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm)
        {
            return Err(ExternalImageError::UnsupportedFormat(format));
        }
        let estimated_bytes = checked_size(width, height, format, self.limits.max_dimension)?;''')
s = replace(s, '            size: (width, height),\n            format,\n            estimated_bytes,', '            size: (width, height),\n            format,\n            encoding,\n            estimated_bytes,')
Path(p).write_text(s)

p = 'render/src/ui/mesh_renderer.rs'
s = read(p)
s = replace(s, '    pipeline_main: wgpu::RenderPipeline,', '    pipeline_main: wgpu::RenderPipeline,\n    pipeline_external_srgb: wgpu::RenderPipeline,')
a = s.index('        let pipeline_main = device.create_render_pipeline(')
b = s.index('        let wireframe_supported =', a)
block = s[a:b]
extra = block.replace('let pipeline_main =', 'let pipeline_external_srgb =').replace('Some("render.ui.pipeline")', 'Some("render.ui.pipeline.external-srgb")').replace('Some("fs_main")', 'Some("fs_external_srgb")')
s = s[:b] + extra + s[b:]
s = replace(s, '            pipeline_main,\n            pipeline_wireframe,', '            pipeline_main,\n            pipeline_external_srgb,\n            pipeline_wireframe,')
s = replace(s, '''                pass.set_bind_group(2, binding, &[]);
                pass.draw_indexed(range.clone(), 0, 0..1);''', '''                // The ID can be registered/replaced after mesh upload. Representation
                // belongs to the live target, never to stale vertex data or a global flag.
                let encoded = matches!(image, DrawImage::External(id)
                    if self.external_images.get(*id).is_some_and(|target|
                        target.encoding() == super::external_image::ExternalImageEncoding::SrgbEncodedOpaque));
                pass.set_pipeline(if encoded { &self.pipeline_external_srgb } else { &self.pipeline_main });
                pass.set_bind_group(2, binding, &[]);
                pass.draw_indexed(range.clone(), 0, 0..1);''')
Path(p).write_text(s)

p = 'render/src/shaders/ui.wgsl'
s = read(p)
s = replace(s, '''@fragment
fn fs_main(input: VSOut) -> @location(0) vec4<f32> {''', '''fn srgb_to_linear(encoded: vec3<f32>) -> vec3<f32> {
    let low = encoded / 12.92;
    let high = pow(max((encoded + 0.055) / 1.055, vec3<f32>(0.0)), vec3<f32>(2.4));
    return select(high, low, encoded <= vec3<f32>(0.04045));
}

@fragment
fn fs_main(input: VSOut) -> @location(0) vec4<f32> {
    return shade_ui(input, false);
}

@fragment
fn fs_external_srgb(input: VSOut) -> @location(0) vec4<f32> {
    return shade_ui(input, true);
}

fn shade_ui(input: VSOut, decode_external_srgb: bool) -> vec4<f32> {''')
s = replace(s, '''        if (input.mode > 9.5 && input.mode < 10.5) { sampled = raster_sample(input.uv); }
        let rgb''', '''        if (input.mode > 9.5 && input.mode < 10.5) { sampled = raster_sample(input.uv); }
        if (decode_external_srgb) {
            // The tagged producer is opaque, so decoding precedes the normal
            // linear tint/output path without any ambiguous alpha unpremultiply.
            sampled = vec4<f32>(srgb_to_linear(sampled.rgb), sampled.a);
        }
        let rgb''')
Path(p).write_text(s)

p = 'render/src/ui/grid.rs'
s = read(p)
s = replace(s, '    /// Update the grid parameters based on the current canvas transform.', '''    /// Encode only for an explicitly tagged opaque display-encoded intermediate.
    /// Default false preserves all existing linear/sRGB-attachment grid producers.
    pub fn set_srgb_encoded_output(&mut self, enabled: bool) {
        self.uniform._padding0[0] = if enabled { 1.0 } else { 0.0 };
    }

    /// Update the grid parameters based on the current canvas transform.''')
Path(p).write_text(s)
p = 'render/src/shaders/ui_grid.wgsl'
s = read(p)
s = replace(s, '    return vec4<f32>(final_color, grid.params1.w);', '''    // Same output transfer as the nodes drawn into a tagged opaque Unorm layer.
    // Other grid consumers retain linear output (padding flag defaults to zero).
    let low = final_color * 12.92;
    let high = 1.055 * pow(max(final_color, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    let encoded = select(high, low, final_color <= vec3<f32>(0.0031308));
    return vec4<f32>(mix(final_color, encoded, grid._padding0.x), grid.params1.w);''')
Path(p).write_text(s)

p = 'app/cell_editor/src/blueprint_paint.rs'
s = read(p)
s = replace(s, '''        let target = match frame.images.get(self.image) {''', '''        use render::ui::external_image::ExternalImageEncoding;
        // Match the final host's blend space in both cached and dynamic paths.
        // Opaque Unorm layers contain display-encoded pixels and must be tagged;
        // an sRGB attachment already decodes automatically when sampled.
        let encoding = if format.is_srgb() {
            ExternalImageEncoding::LinearPremultiplied
        } else {
            ExternalImageEncoding::SrgbEncodedOpaque
        };
        let target = match frame.images.get(self.image) {''')
s = replace(s, '            Some(target) if target.size() == (width, height) && target.format() == format => {', '            Some(target) if target.size() == (width, height) && target.format() == format && target.encoding() == encoding => {')
s = replace(s, '                .create_target(self.image, width, height, format)', '                .create_target_with_encoding(self.image, width, height, format, encoding)')
s = replace(s, '        let grid = self.renderer.as_mut().unwrap();\n        grid.update_state(', '''        let grid = self.renderer.as_mut().unwrap();
        grid.set_srgb_encoded_output(encoding == ExternalImageEncoding::SrgbEncodedOpaque);
        grid.update_state(''')
Path(p).write_text(s)
p = 'app/cell_editor/src/blueprint_pan_gpu.rs'
s = read(p)
s = replace(s, '        let format = frame', '''        // Keep the host blend space. BlueprintGrid tags an opaque Unorm target
        // as sRGB-encoded so the outer consumer decodes it exactly once; changing
        // only this attachment to sRGB would change shadow/glyph alpha blending.
        let format = frame''')
Path(p).write_text(s)

# Extend the existing low-level pixel suite: live replacement must select the
# correct shader without mesh rebuild, and all non-tagged images stay unchanged.
p = 'render/tests/external_image_composition.rs'
s = read(p)
s += r'''

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn tagged_opaque_unorm_targets_decode_once_and_follow_live_replacement() {
    pollster::block_on(async {
        use render::ui::external_image::ExternalImageEncoding;
        let ctx = context().await;
        let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut gpu = renderer(&ctx);
        let encoded = ExternalImageId::new();
        let linear = ExternalImageId::new();
        let font = FontAtlas::default_shared();
        let mesh = {
            let mut font = font.borrow_mut();
            let mut paint = Renderer::new(&mut font, None);
            paint.draw_external_image(encoded, rect([0., 0.], [64., 64.]), Color32::white());
            paint.draw_external_image(linear, rect([64., 0.], [128., 64.]), Color32::white());
            paint.into_mesh()
        };
        gpu.upload_mesh(&ctx, &mesh);
        let tagged = gpu.external_images_mut().create_target_with_encoding(
            encoded, 4, 4, wgpu::TextureFormat::Rgba8Unorm, ExternalImageEncoding::SrgbEncodedOpaque).unwrap();
        let ordinary = gpu.external_images_mut().create_target(linear, 4, 4, FORMAT).unwrap();
        let display = wgpu::Color { r: 25./255., g: 111./255., b: 201./255., a: 1. };
        let linear_color = wgpu::Color {
            r: f64::from(math::linear_f32_from_gamma_u8(25)),
            g: f64::from(math::linear_f32_from_gamma_u8(111)),
            b: f64::from(math::linear_f32_from_gamma_u8(201)), a: 1.,
        };
        let pixels = compose(&ctx, &gpu, &[(tagged.view(), display), (ordinary.view(), linear_color)]).await;
        near(at(&pixels, 24, 24), [25, 111, 201, 255]);
        near(at(&pixels, 88, 24), [25, 111, 201, 255]);
        // Invalid tags fail before allocation and cannot discard the live target.
        assert!(gpu.external_images_mut().create_target_with_encoding(
            encoded, 4, 4, FORMAT, ExternalImageEncoding::SrgbEncodedOpaque).is_err());
        assert!(Arc::ptr_eq(gpu.external_images().get(encoded).unwrap(), &tagged));
        gpu.begin_frame();
        let replacement = gpu.external_images_mut().create_target(encoded, 4, 4, FORMAT).unwrap();
        let pixels = compose(&ctx, &gpu, &[(replacement.view(), linear_color)]).await;
        near(at(&pixels, 24, 24), [25, 111, 201, 255]);
        near(at(&pixels, 88, 24), [25, 111, 201, 255]);
        assert_eq!(gpu.current_frame_stats(false).mesh_upload_bytes, 0);
        assert_eq!(gpu.external_images().stats().images, 2);
        no_validation_errors(scope).await;
    });
}
'''
Path(p).write_text(s)

Path('app/cell_editor/docs/blueprint-color-composition.md').write_text('''# Blueprint 缓存与动态绘制的颜色一致性

静止时，节点/连线和不透明网格合成到一个 ExternalImage；按住节点时使用动态几何。
原来普通 Unorm 缓存存着手工 sRGB 编码后的节点像素，外层却按线性输入再次编码，造成发白。

只把缓存换成 sRGB 纹理可以修复不透明底色，但会把缓存的 alpha 混合改成线性空间，
而普通 Unorm 屏幕的动态路径仍在显示编码空间混合。真实像素回归发现阴影和边缘仍不一致。
最终实现保留两条路径一致的目标格式/混合方式，不以调色或放宽阈值掩盖这个差异。

普通非 sRGB 输出下，蓝图不透明中间层显式标记 `SrgbEncodedOpaque`。网格输出与节点
采用相同传递函数；外层按目标的实时标记先解码，再走原线性 tint 与最终输出。
sRGB 附件与所有普通 ExternalImage 保持原来的 `LinearPremultiplied` 契约，硬件采样
已解码的图像不得再次标记。标记只允许 RGBA/BGRA Unorm；透明生产者不得使用此例外。

表示信息属于已注册 GPU 目标，不能从 Unorm 格式猜测，也不缓存进旧顶点：注册/替换后
直接按当前目标选择对应 fragment 入口。普通图片、字体和后续绘制恢复正常入口。
不新增第二张视口纹理、不复制整幅图、不关闭缓存、不改变主题、事务或输入。
不需要 texture view 格式重解释，因此没有引入 WebGL/GLES 不支持的 view_formats 需求。

## 验证

```sh
cargo test --locked -p cell_editor --lib ui::blueprint_pan_visual -- --ignored --nocapture --test-threads=1
cargo test --locked -p render --test external_image_composition
```

RGBA/BGRA，各自 Unorm/UnormSrgb：同样像素容差比较空闲缓存、平移/缩放、按住未移动、
松开和取消拖动，检查画布内外、真实路径切换、GPU validation 与目标数量。
额外验证编码目标与普通目标交错绘制、迟到注册、相同 ID 替换后不重建 mesh、错误标记
被拒绝且原注册仍保留。GPU 原生读回不能代替真实浏览器 WebGPU/WebGL2 的视觉验收。
''')
for path, line in [
    ('app/cell_editor/README.md', '\nBlueprint 缓存/动态绘制的颜色契约与跨格式像素回归见\n[蓝图颜色合成](docs/blueprint-color-composition.md)。\n'),
    ('render/README.md', '\n非 sRGB 最终输出下的不透明 UI 中间层可显式使用 `ExternalImageEncoding::SrgbEncodedOpaque`；\n其 RGB 由消费者解码后才应用 tint/输出。只允许 RGBA/BGRA Unorm 且每像素 alpha=1，\n不得用于透明生产者，也不得根据格式自动猜测。默认 ExternalImage 和 sRGB 纹理仍保持\n线性预乘采样契约。实时目标替换无需重新上传 mesh；见 external_image_composition 像素回归。\n'),
]:
    p = Path(path)
    p.write_text(p.read_text() + line)

# Evidence capture is opt-in and does not alter tolerance or render state.
p = Path('app/cell_editor/src/ui/blueprint_pan_visual.rs')
s = p.read_text()
s = replace(s, '    let pixels = readback', '    let mut pixels: Vec<u8> = readback')
s = replace(s, '    readback.unmap();', '''    readback.unmap();
    if matches!(ctx.surface_config().unwrap().format,
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb) {
        for pixel in pixels.chunks_exact_mut(4) { pixel.swap(0, 2); }
    }''')
s = replace(s, '    // Render-target quantization can move a few antialiased edge pixels;', '''    if let Some(directory) = std::env::var_os("CELL_BLUEPRINT_COLOR_PIXELS") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        for (label, capture) in [("cpu", cpu), ("gpu", gpu)] {
            image::save_buffer(directory.join(format!("{name}-{label}.png")),
                &capture.pixels, WIDTH, HEIGHT, image::ColorType::Rgba8).unwrap();
        }
    }
    // Render-target quantization can move a few antialiased edge pixels;''')
p.write_text(s)
