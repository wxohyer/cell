"""Scoped two-stage migration run in an isolated GitHub Actions checkout.

`tests` installs the non-sRGB regression on the unchanged product.
`fix` updates the offscreen producer format and records its sampling contract.
The workflow removes this transport script before publishing the tested source.
"""
from pathlib import Path
import subprocess
import sys

BASE_BLOBS = {
    'app/cell_editor/src/blueprint_pan_gpu.rs': '98219bb929caace94cbdcff1fbde566bd6c0843f',
    'app/cell_editor/src/blueprint_paint.rs': '182249615873e87751f98b2775b0d283da9eb5e8',
    'render/src/ui/grid.rs': '874f5c9fd06a5cc5d9bf2450a17226820ab65bc0',
    'app/cell_editor/src/ui/blueprint_pan_visual.rs': '0348630bcef2e2810ccbc6e80f70a62fb0803096',
}

def read(path: str) -> str:
    expected = BASE_BLOBS[path]
    actual = subprocess.check_output(['git', 'hash-object', path], text=True).strip()
    if actual != expected:
        raise RuntimeError(f'{path}: source drift: {actual} != {expected}')
    return Path(path).read_text()

def replace(text: str, old: str, new: str, count: int = 1) -> str:
    if text.count(old) != count:
        raise RuntimeError(f'Expected {count} replacement sites, got {text.count(old)}: {old[:100]}')
    return text.replace(old, new)

def tests() -> None:
    path = 'app/cell_editor/src/ui/blueprint_pan_visual.rs'
    text = read(path)
    text = replace(text, 'const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;\n', '')
    # Readbacks must use the actual surface format, not silently keep the old sRGB target.
    text = replace(text, '\n        format: FORMAT,', '\n        format: ctx.surface_config().unwrap().format,')
    # Above appears once in the texture descriptor; surface descriptor has different indentation.
    text = replace(text, '''#[test]
#[ignore = "requires GPU: whole-editor CPU/GPU layer transitions and dynamic fallback"]
fn blueprint_pan_layer_transitions_match_cpu_pixels() {
    let (_temporary, mut app) = super::blueprint_pan_perf::fixture();
    pollster::block_on(async {''', '''#[test]
#[ignore = "requires GPU: whole-editor CPU/GPU layer transitions and dynamic fallback"]
fn blueprint_pan_layer_transitions_match_cpu_pixels() {
    check_layer_format(wgpu::TextureFormat::Rgba8UnormSrgb);
}

#[test]
#[ignore = "requires GPU: Web-style non-sRGB presentation and sRGB offscreen composition"]
fn blueprint_pan_layer_non_srgb_rgba_matches_cpu_pixels() {
    check_layer_format(wgpu::TextureFormat::Rgba8Unorm);
}

#[test]
#[ignore = "requires GPU: Web-style non-sRGB presentation and sRGB offscreen composition"]
fn blueprint_pan_layer_non_srgb_bgra_matches_cpu_pixels() {
    check_layer_format(wgpu::TextureFormat::Bgra8Unorm);
}

#[test]
#[ignore = "requires GPU: BGRA sRGB presentation and explicit offscreen format"]
fn blueprint_pan_layer_srgb_bgra_matches_cpu_pixels() {
    check_layer_format(wgpu::TextureFormat::Bgra8UnormSrgb);
}

fn check_layer_format(format: wgpu::TextureFormat) {
    let (_temporary, mut app) = super::blueprint_pan_perf::fixture();
    pollster::block_on(async {''')
    text = replace(text, '\n                format: FORMAT,', '\n                format,')
    text = replace(text, '        let mut renderer = render::UiMeshRenderer::new_with_format(&ctx, FORMAT);', '''        eprintln!("BLUEPRINT_COLOR_BACKEND {:?} format={format:?}", adapter.get_info());
        let mut renderer = render::UiMeshRenderer::new_with_format(&ctx, format);''')
    # Every comparison writes a quantitative diagnostic, even when it passes.
    text = replace(text, '    // Render-target quantization can move a few antialiased edge pixels;', '''    eprintln!("BLUEPRINT_COLOR_COMPARE name={name} inside={inner} outside={outer} area={area}");
    // Render-target quantization can move a few antialiased edge pixels;''')
    text = replace(text, '''    compare(
        &cpu,
        &gpu,
        app.blueprint_views.canvas_geometry().unwrap().bounds,
        name,
    );''', '''    let label = format!("{:?}-{name}", ctx.surface_config().unwrap().format);
    compare(
        &cpu,
        &gpu,
        app.blueprint_views.canvas_geometry().unwrap().bounds,
        &label,
    );''')
    # Same selected node and same hovered header: a press must not change the rest of the canvas.
    text = replace(text, '''        let mut input = input::UiInputCollector::default();
        input.pointer_moved(point);
        input.primary_pressed();
        let pressed = capture(''', '''        let outcome = app.project_controller.blueprint_select_node(Some(node));
        app.apply_project_outcome(outcome);
        let mut input = input::UiInputCollector::default();
        input.pointer_moved(point);
        capture(&mut app, &ctx, &mut renderer, &input.next_frame_with_delta(None, 0.)).await;
        let idle = capture(&mut app, &ctx, &mut renderer, &input.next_frame_with_delta(None, 0.)).await;
        input.primary_pressed();
        let pressed = capture(''')
    text = replace(text, '''        input.pointer_moved(point + Vec2::new(18., 12.));''', '''        assert!(pressed.vertices > idle.vertices, "held node must use the dynamic UI path");
        let bounds = app.blueprint_views.canvas_geometry().unwrap().bounds;
        compare(&idle, &pressed, bounds, &format!("{format:?}-idle-to-held"));
        input.primary_released();
        let released = capture(&mut app, &ctx, &mut renderer, &input.next_frame_with_delta(None, 0.)).await;
        compare(&idle, &released, bounds, &format!("{format:?}-released-to-cache"));
        assert_eq!(app.project_controller.blueprint_snapshot().unwrap().document_revision, revision,
            "press/release without movement cannot modify the author");
        input.primary_pressed();
        capture(&mut app, &ctx, &mut renderer, &input.next_frame_with_delta(None, 0.)).await;
        input.pointer_moved(point + Vec2::new(18., 12.));''')
    Path(path).write_text(text)

def fix() -> None:
    path = 'render/src/ui/grid.rs'
    text = read(path)
    text = replace(text, '''    pub fn new(ctx: &RenderContext) -> Self {
        let consumer = ctx''', '''    pub fn new(ctx: &RenderContext) -> Self {
        let format = ctx.surface_config().expect("UiGridRenderer requires a configured surface").format;
        Self::new_with_format(ctx, format)
    }

    /// Explicit render-target format for offscreen producers. The target need not
    /// share the presentation surface's encoding or channel order.
    pub fn new_with_format(ctx: &RenderContext, format: wgpu::TextureFormat) -> Self {
        let consumer = ctx''')
    text = replace(text, '        Self::with_consumer(ctx, consumer).expect("UI grid allocation")', '        Self::with_consumer_and_format(ctx, format, consumer).expect("UI grid allocation")')
    text = replace(text, '''    pub fn with_consumer(
        ctx: &RenderContext,
        consumer: ConsumerLease,
    ) -> Result<Self, ResourceBudgetError> {
        let scope''', '''    pub fn with_consumer(
        ctx: &RenderContext,
        consumer: ConsumerLease,
    ) -> Result<Self, ResourceBudgetError> {
        let format = ctx.surface_config().expect("UiGridRenderer requires a configured surface").format;
        Self::with_consumer_and_format(ctx, format, consumer)
    }

    /// Budgeted counterpart of `new_with_format`; legacy surface constructors
    /// keep their original behavior and all allocations remain device-accounted.
    pub fn with_consumer_and_format(
        ctx: &RenderContext,
        format: wgpu::TextureFormat,
        consumer: ConsumerLease,
    ) -> Result<Self, ResourceBudgetError> {
        let scope''')
    text = replace(text, '''        let format = ctx
            .surface_config()
            .map(|config| config.format)
            .expect("UiGridRenderer requires a configured surface");
''', '')
    Path(path).write_text(text)

    path = 'app/cell_editor/src/blueprint_paint.rs'
    text = read(path)
    text = replace(text, '''/// Uses the same GPU grid renderer and shader as the established Blueprint app.''', '''/// The Blueprint target is an intermediate sampled image, not the presentation
/// surface. An sRGB attachment stores linear producer output with hardware encoding;
/// its sampled view decodes it back to linear for ExternalImage composition. The
/// grid is opaque, so the combined grid/wire/node target is also premultiplied.
pub(crate) const BLUEPRINT_TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// Uses the same GPU grid renderer and shader as the established Blueprint app.''')
    text = replace(text, '''        let format = frame
            .context
            .surface_config()
            .ok_or("网格需要已配置的绘图表面")?
            .format;''', '        let format = BLUEPRINT_TARGET_FORMAT;')
    text = replace(text, '            self.renderer = Some(render::UiGridRenderer::new(frame.context));', '            self.renderer = Some(render::UiGridRenderer::new_with_format(frame.context, format));')
    Path(path).write_text(text)

    path = 'app/cell_editor/src/blueprint_pan_gpu.rs'
    text = read(path)
    text = replace(text, '''        let format = frame
            .context
            .surface_config()
            .ok_or("蓝图需要已配置的绘图表面")?
            .format;''', '''        // Must match the grid's sampled intermediate target, not the swapchain.
        // Using a plain Web Unorm surface here would manually encode sRGB into
        // that texture and then encode it again when the Workbench samples it.
        let format = crate::blueprint_paint::BLUEPRINT_TARGET_FORMAT;''')
    Path(path).write_text(text)
    doc = Path('app/cell_editor/docs/blueprint-color-composition.md')
    doc.write_text('''# Blueprint 缓存与动态绘制的颜色一致性

蓝图离屏纹理是 `ExternalImage` 中间结果，不是最终浏览器 Canvas。它固定使用
`Rgba8UnormSrgb`，网格与缓存节点的管线使用相同显式格式，不再继承 surface format。
网格铺满不透明背景，节点/连线在其中合成，最终采样仍遵守线性预乘 RGB 的协议。
纹理格式负责存储编码与采样解码，最终屏幕只在最后一个输出阶段编码一次。

旧路径在 `Rgba8Unorm/Bgra8Unorm` 屏幕下让 UiMeshRenderer 手工编码中间纹理，
随后外部图像采样把编码值误当线性值，再次编码。静止时缓存变白，按住节点切换到
动态几何路径后变正常。修复不改变主题、曝光、全局 shader、事务和输入手势。

`UiGridRenderer::new_with_format` 和 `with_consumer_and_format` 为离屏生产者声明
真实目标格式；已有 `new` / `with_consumer` 仍沿用 surface，保持其他调用方行为。
设备、图集、尺寸与目标生命周期仍走原资源管理，既不新增第二张蓝图目标，也不禁用缓存。

## GPU 回归

```sh
cargo test --locked -p cell_editor --lib ui::blueprint_pan_visual -- --ignored --nocapture --test-threads=1
```

四种最终目标：RGBA/BGRA，各自 Unorm 与 UnormSrgb。比较首次 CPU/缓存交接、平移、
缩放、分数位平移，以及相同选中/悬停下的空闲→按住未移动→松开、拖动→取消。
统计画布内外差异像素；检查缓存确实减少工作台顶点数，按住进入动态路径，
GPU validation无错误，资源目标数量不增长，纯按放与取消不修改作者版本。

非 sRGB 回归必须先在未改生产代码上失败，再以相同断言验证修复。小量颜色量化和
边缘抗锯齿差异使用既有像素容差，不能用宽松阈值掩盖整片变白。非 sRGB 原生纹理测试
覆盖相同格式/着色器错误链路，但不代替真实浏览器 WebGPU/WebGL2 与 macOS 视觉验收。
''')
    for path, line in [
        ('app/cell_editor/README.md', '\nBlueprint 离屏缓存与动态绘制的颜色契约及跨格式像素回归见\n[蓝图颜色合成](docs/blueprint-color-composition.md)。\n'),
        ('render/README.md', '\n二维网格的离屏生产者可用 `UiGridRenderer::new_with_format` 或\n`with_consumer_and_format` 指定真实目标格式，不能默认把 surface 格式当作中间采样格式。\n')]:
        p = Path(path)
        p.write_text(p.read_text() + line)

if __name__ == '__main__':
    {'tests': tests, 'fix': fix}[sys.argv[1]]()
