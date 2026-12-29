# EUI 已落地优化台账与避坑红线

本文档记录已合入并验证的性能、带宽、内存与体积优化，以及对应防回退红线。架构与行为契约见 [CONTRACTS.md](CONTRACTS.md)。

---

## 1. GPU 管线、合批与带宽优化

| 优化项 | 关键位置 | 实测收益 | 避坑红线 |
| --- | --- | --- | --- |
| **`SurfaceInstanceCompact`（96B）& `GlyphInstanceCompact`（32B）** | `graphics/src/surface_gpu.rs`、`graphics/src/glyph_gpu.rs`、`render/src/ui/surface/pipeline.rs` | 共享裁剪表去重，实例上传带宽降低 **85%–90%**（`Surface` 紧凑打包省 ~60%+ 裁剪冗余） | 新增字段前必须保持字节对齐编译期断言；禁止把完整 `clip_min/max/radius` 退回每个实例逐份重复携带 |
| **Early-Z 实色大面板写入 Pass 1 深度 & 外部贴图不再整帧禁用** | `render/src/ui/mesh_renderer/mesh_compile.rs`、`render/src/ui/mesh_renderer/frame_and_passes.rs`、`eui/src/widgets/surface/legacy_bridge.rs` | 大面板深度覆盖率由 **0% 提升至 61.0%–72.9%**；单张外部贴图/视口图不再整帧关闭 Early-Z（改为按 draw step 切换 `pipeline_external_srgb_depth`） | Pass 1 着色器严禁出现 `discard`；必须严格执行内缩与裁剪求交，且动态 `transform_id != 0` 节点禁止进入 Pass 1；`FlatRectFastPath` 实色直角 `Frame` 必须直走 `add_rect`（`mode == 0.0`） |
| **`wgpu::RenderBundle` 录制复用** | `render/src/ui/mesh_renderer.rs`、`frame_and_passes.rs`、`setup_and_uploads.rs`、`images_and_surfaces.rs` | 普通主通道与 Early-Z 通道缓存 `RenderBundle`，纯 Uniform / 变换槽更新期间免去每帧重复录制 DrawCall 与管线绑定 | 仅允许在 mesh 上传、图集/外部图/绑定变化时递增 `bundle_state_version` 失效；严禁在无结构变化的常规帧里无条件调用 `invalidate_render_bundle()` |
| **GPU Transform-Only 矩阵槽位表（32B）** | `graphics/src/paint.rs`、`render/src/shaders/{ui,ui_glyph}.wgsl`、`render/src/ui/surface/surface.wgsl`、`setup_and_uploads.rs` | 通过 `update_transform_slot(s)` 原地 `queue.write_buffer` 写入 32B，支持零重编 `UiMesh`、零顶点重传且不失效 `RenderBundle` | 槽位 0 固定为 `IDENTITY`；跨 base/overlay 合并时必须重映射 `transform_id`；`GlyphClipRect._pad[0]` 已复用为 `transform_id`（保持 32B 零膨胀） |
| **`StagingBelt` RAII 退出兜底 & `PipelineCache` 持久化** | `render/src/ui/mesh_renderer/setup_and_uploads.rs` | 热路径消除驱动层隐式拷贝卡顿，错误早退时 guard 自动 `finish()` + `recall()` 一次；桌面端缓存 PSO 降低冷启动编译开销 | `StagingBelt` 脏状态下禁止漏调 `finish()`/`recall()`；`PipelineCache` 对不支持后端（WebGPU/GL）与损坏缓存必须静默降级重建 |
| **常规单批合批与增量缓冲上传** | `render/src/ui/mesh_renderer/`、`eui/src/widgets/scene/` | 常规 UI pass 保持单批合批；Vertex/Index buffer 按二次幂容量复用，内容未变时 `mesh_upload_bytes == 0`，仅上传连续脏区间 | 禁止把诊断 wireframe/overlay 混入常规单批；`UiRenderStats.mesh_upload_bytes` 统计实际提交字节而非 buffer 容量 |
| **`ui.wgsl` 非 sRGB 冗余反预乘清理** | `render/src/shaders/ui.wgsl` | 跳过非 sRGB 目标上不必要的反预乘→再预乘，消除重复 ALU 与精度损失 | 改动混合模式时必须核对全部 UI 着色器均为单次 PMA 输出，并用 naga 校验全量着色器 |

## 2. CPU 热路径与帧失效优化

| 优化项 | 关键位置 | 实测收益 | 避坑红线 |
| --- | --- | --- | --- |
| **`text_edit` 拖拽选区回退根治** | `eui/src/widgets/widget/capabilities.rs`、`scene/routing.rs`、`scene/index.rs`、`text_input/interaction.rs` | 热路径跳过无障碍语义构建，并将 `semantics_text_runs()` 双次 `partition_point` 改为单趟 $O(N)$ 双指针 + 预分配；拖拽选区耗时恢复 **~12.9×** | `hit_result_reversed` 与 `WidgetTreeIndex::collect_active` 必须保持调用 `widget_state_without_semantics()`，禁止退回完整 `widget_state()` |
| **`SurfaceTelemetrySnapshot` 防自激重绘** | `eui_studio` / `Surface` 遥测面板 | 避免 `frame_ms` 自身更新反向触发基础场景重绘，守住静止态低负载与 `PassThrough` Portal 局部刷新边界 | 高频遥测/诊断面板必须走 `PassThrough` Portal 截断追加，禁止通过普通 `Label` binding 周期性脏化整棵基础树 |
| **Early-Z 编译 scratch 复用 & 逆序遍历** | `render/src/ui/mesh_renderer/mesh_compile.rs` | 复用编译期临时 `Vec` 容量，逆序遍历不透明矩形减少无效分配与重复状态切换 | 复用前必须彻底 `clear()` 上一帧切片，防止跨帧脏数据残留 |
| **Clean 子树跳过与空闲零重绘** | `eui/src/widgets/scene/`、`eui/src/widgets/list.rs`、`eui/src/widgets/tab/widget_impl.rs` | 真正 idle 的输入直接复用 `Arc<UiMesh>`；`ListView::layout/arrange` 仅在尺寸/脏/行数变化时重算几何；`TabView::render` 跳过视口外标签 | 显式 `request_paint` 必须保留请求者身份，不得被最终 mesh 复用判定吞掉；滚动条淡入淡出到达 0/1 后必须停止 `needs_frame()` |
| **Analytic SDF 与 NineSlice 共享网格** | `eui` Frame 绘制、`cell_graphics` | 1000 Frame CPU 样本（`frame_render` 基准）：analytic fill+stroke+shadow 约 **65.6 µs**，单 pass NineSlice（16v/54i）约 **68.0 µs**，而三 pass `SdfNineSlice` 约 **326.7 µs** | 统一圆角默认走 analytic SDF；多 pass `SdfNineSlice` 必须保持显式 opt-in |

## 3. 构建、分配器与体积瘦身

| 优化项 | 关键位置 | 实测收益 | 避坑红线 |
| --- | --- | --- | --- |
| **`unicode-linebreak 0.1.5` 替换旧 Unicode 10 表** | `eui_font` | 删除 **-1,563 行** 手工断行表，`wasm32` `libeui_font` 产物体积 **-13.6%** | 禁止重新引入内嵌大号 Unicode 静态数组；升级断行依赖需同步回归 CJK/标点断行测试 |
| **`eui_font` wasm32 移除运行时 `sha2`** | `eui_font` | 移除 wasm32 对 `sha2` 的运行时依赖，节省 `.rlib` 约 **160 KiB**（`.o` 约 **19.5 KiB**） | 识别内置字体（如 `JetBrainsMono`）优先用构建期/元数据标记，禁止在热路径或 wasm32 上对整份字体字节做 SHA-256 |
| **`SurfaceStyle::to_json_string` 去 `serde_json::json!`** | `eui/src/widgets/surface/` | 减少重复宏展开与代码体积（原 `to_json_string` +9.4 KiB / `parse_node_decorations` +15.0 KiB） | 序列化/解析字段优先使用查表驱动 helper，避免为每个字段手写膨胀的宏分支 |
| **`mimalloc` 原生全局分配器 + LLVM PGO** | `Cargo.toml`、`examples/eui_studio/`、`app/cell_editor/`、`scripts/build_pgo.py` | 原生桌面构建启用 `mimalloc 3.7.3`；新增 `[profile.pgo]` 与三阶段自动 PGO 构建脚本（`instrument` → `profile` → `use`） | `mimalloc` 必须保持 `not(target_arch = "wasm32")` 且让位给 `allocation-observation` 观测分配器；`build_pgo.py` 训练负载需覆盖真实滚动/拖拽/面板切换 |

## 4. 字体内存基准门（`font_memory_probe`）

`font_memory_probe` 通过公开 `FontManager` / `FontAtlas` / `Renderer` 执行 CPU 字体工作负载，供同入口 A/B 与生命周期回归使用：

- **构建与单测**：
  ```bash
  cargo build --locked --release -p eui --example font_memory_probe
  cargo test --locked --release -p eui --example font_memory_probe
  ```
- **核心场景**：`empty`、`directory`、`register`、`measure`、`layout`、`ladder`（1/100/1000/5000 CJK）、`lifecycle`（多轮 create/drop atlas）。
- **低水位基准门**：十轮 `create/drop` 的 `cycle 2 → 10` 低水位增长必须 **< 5% 且 < 20 MB**；`footprint`、`RSS`、owner/lease 与报告开销必须分开记录，禁止通过手动 `trim` 或改动负载伪造通过。
- **统计边界**：`manager_stats` 中的 backend residency、source memory 与逻辑 measurement residency 独立观察；CPU 探针不替代 GPU 上传或窗口真实交互验收。

## 5. 常用验证与基准入口

- **UI 渲染与 WGSL 校验**：`cargo test -p render --lib ui::`（真机 Metal GPU 回归附加 `-- --ignored`）
- **图元与布局几何**：`cargo test -p cell_graphics --lib`
- **控件与微交互**：`cargo test -p eui --lib`
- **Frame / TextEdit 基准**：`cargo bench -p eui --bench frame_render`、`cargo bench -p eui --bench text_edit`
- **跨平台编译门**：`cargo check -p eui -p eui_winit -p eui_studio` 与 `cargo check -p eui -p eui_winit -p render --target wasm32-unknown-unknown`
- **PGO 构建**：`python3 scripts/build_pgo.py --package eui_studio --bin eui_studio --run-args "--autoplay"`
