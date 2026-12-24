# EUI 类库需求（ui_effects_lab 二期集成反馈）

> 背景：arena/ui_effects_lab 二期把参数面板/画廊改用 cell EUI 类库
> （eui + eui_components + eui_winit 声明式 XML/CSS），特效舞台作为
> 外部图像生产者编码进宿主 encoder。集成成功，以下是过程中确认的缺口，
> 按影响排序。每条含现状证据与期望 API。未修改 EUI 代码。

## 已满足（无需改动）

- 声明式 Slider/Button/Label/ScrollView/DockPanel/ImageViewport 足够搭面板；
  Slider 有命令式 `set_bounds/set_value`，动态参数范围可同步。
- `Visibility` 包装控件 + `set_visibility(Collapsed)` 可动态隐藏参数行。
- `token(color.*)` 样式 + `ThemeDefinition::light/dark().resolve()` +
  `DeclarativeUi::set_theme` 明暗切换完整。
- 外部图像生产者路径可用：`encode_gpu_frame` + `frame.images.create_target`
  + `pin_frame` + 自有 wgpu 管线 `render_into(encoder)`，与 UI 同帧合成。
- 文件拖放：`InputFrame::dropped_file()` 给路径与位置；剪贴板：
  `take_clipboard_text`。参数 JSON 复制已用此实现。
- 宿主持 surface/窗口/输入，应用不自建 surface。一期自建时 wgpu
  `Instance` 局部变量提前 drop 导致 macOS `SurfaceId(0,1)` 不存在崩溃，
  宿主路径结构性消除此类问题。

## 需求 1：ImageViewport 绝对指针流（影响最大）

现状：`ViewportIntent` 只有 `Orbit/Pan`（delta）、`Zoom`、`Activate(point)`、
`Cancel`。卡片拖拽需要按下点、绝对位置移动、松开（含速度估计），
只能绕到 `process_input` 读全局指针，再手动用 viewport bounds 做
命中仲裁（面板/舞台谁消费全靠应用猜，拖出舞台后捕获语义自理）。

期望：`ViewportIntent::Pointer { phase: Down/Move/Up/Cancel, local_pos, buttons }`
或等价的本地坐标指针事件流，带指针捕获（按下后移出区域仍收到 Move/Up），
且与 UI 控件命中互斥由宿主保证。

## 需求 2：声明式动态绑定 visible / slider bounds

现状：`Visibility state`、Slider `min/max` 都是静态属性；动态场景
（参数表随特效变化）必须命令式 downcast 同步
（`with_widget_mut_as::<Visibility/Slider>`），且先收集 id 避借用冲突。

期望：`bind-visible="key"`、`bind-min/bind-max` 或 view-model 驱动的
属性绑定；或提供子树重建 API（按 key 替换声明片段）。

## 需求 3：独立 workspace 集成文档/patch 传递

现状：arena 独立 workspace path 引用 eui 时，eui_font 编译失败
（`UnicodeBuffer::set_shaping_limits` 等不存在），原因是 cell 根
`[patch.crates-io]` 的 harfrust/skrifa/read-fonts vendored 补丁不随
path 依赖传递，必须在应用 Cargo.toml 手工复制四条 patch
（wgpu/harfrust/skrifa/read-fonts），无文档提示，报错指向 eui_font 内部。

期望：集成指南列明必需 patch 清单；或把补丁收敛为 eui_font 的
path 依赖/feature，使外部 workspace 开箱可编译。

## 需求 4：外部图像生产者契约文档

现状：`create_target` 的 format/encoding（LinearPremultiplied vs sRGB）、
`reserve_dynamic_upload` 何时必需（queue.write_buffer 小 uniform 是否要预留）、
设备重建后纹理失效的通知方式，都要读 fluid_lab 源码反推。
本应用设备重建后只能提示用户重新拖放图片（自有纹理丢失无回调）。

期望：最小 custom-wgpu-producer 示例 + 契约说明（编码、预算预留、
device 变化回调或 generation 失效信号）。

## 需求 5：文件拖放 hover 反馈

现状：只有 drop 完成事件（`dropped_file`），拖拽悬停/取消不进应用
（input dispatch 注释明示）。无法做「松手替换卡面」高亮提示，
也无法按扩展名预检拒绝。

期望：drag-over 位置 + 文件类型预检回调（web 已有 `web_can_drop_files`，
native 缺等价物）。

## 需求 6：主题 token 导出给自有 shader

现状：舞台明暗靠应用手动同步 bool；EUI palette（canvas/surface/accent）
无法读出传给自有 WGSL，舞台纸面色与面板 token 只能手工对齐，易漂移。

期望：`Theme` 提供 palette 颜色查询 API（sRGB/linear），供外部渲染器对齐。

## 需求 7：宿主 device limits 文档/可协商提升

现状：宿主 device 用默认 limits，`max_storage_buffers_per_shader_stage = 4`。
外部 compute 生产者（如揉纸布料 src/dst/prev/head/chain 共 5 个 storage
buffer）在云机 llvmpipe（limits 宽松）正常、macOS 本机建 bind group layout
直接 validation panic。应用侧已合并 head+chain 到 4 个绕过，不要求改宿主。

期望：集成文档明示宿主 limits 基线；或允许应用在启动时声明所需 limits，
宿主按 adapter 能力协商提升（至少 storage buffers / bind groups 常见项）。
