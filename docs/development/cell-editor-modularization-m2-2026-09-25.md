# Cell Editor 模块化 M2：CPU 与 GPU 资源共用底座

2026-09-25。承接 [M0 运行基线](cell-editor-modularization-m0-baseline-2026-09-25.md)
与 [M1 目录迁移](cell-editor-modularization-m1-2026-09-25.md)。本阶段把已经被 Scene、
Model、Material、Effect 和缩略图共同使用的缓存能力转到独立所有者；不增加第二份缓存。

## 所有权与授权

- `editor/resources` 拥有 `ResourceCache`、`PreparedResources` 和 Effect 静态资源校验。
  `scene_editor` 只保留兼容重导出；`cell_editor` 的正式注入路径直接使用
  `editor_resources::resource_cache::ResourceCache`。它在一个项目控制器内只创建一份 Arc，
  所有消费者共享。内容键只用于去重；每次访问仍由 Scene/Asset loader 经当前
  ProjectSession 授权完整 descriptor、角色、版本和资源预算。
- Scene 的作者文档遍历、`SceneLoadPlan`、`SceneResourceSnapshot` 与带 Scene 限额/统计的
  `AssetResourceSnapshot` 暂留 `editor/scene`。后者是 M4 拆资源预览时需要进一步分离的
  只读适配层；本阶段不复制 Loader，也不为消除文件名而制造 Scene ↔ Resources 依赖环。
- `render` 的设备域新增不可变 `MaterialPool`。`material_key` 不再使用 serial，而是
  材质 uniform 字节、五个有序贴图物理表示、采样器表示、显示需求及混合/双面状态的
  SHA-256 键。Scene 与预览各自保留作者版本映射和逻辑租约，同设备上相同内容只上传
  一份 uniform/bind group；缓存绑定保活所引用的贴图、采样器与内置白图。相机、动画
  pose、Gizmo 和可编辑状态不进入这个物理池。

## 验证与待验

- `editor_resources` 16 项单元测试和 `scene_editor` 资源/项目测试通过；共享 cache
  测试覆盖授权重检、不同版本、污染 previous、预算、取消和重复解码。
- `render` 静态场景 GPU 38 项、材质预览 9 项、Effect 8 项及渐进加载可运行项通过。
  两个独立渲染器的相同材质第二次上传为 0，物理 Material 计费一份；放弃候选与
  在途帧的预算、像素和回滚测试仍通过。测试设备为 Apple M4 Metal。
- `cargo check --locked --target wasm32-unknown-unknown -p cell_editor` 通过。
- 浏览器 `?cell-scene-demo=create` 实际显示两立方体、地面网格与 Inspector，
  首帧状态 `ready: true, error: null`；点击 Cube Right 后层级选中、Gizmo 与 Inspector
  跟随。启动最初两秒有 3 条 `GPU frame submission rejected: submitted frame count exceeded`
  日志，随后交互未新增。用 M1 提交 `1a6e9ef7` 独立 checkout 在同机同浏览器跑
  相同示例，也出现 2 条同类启动日志，因此这是现有 Web 帧背压问题，M2 未引入；
  M7 须消除或正确延迟提交，不能把 `ready` 当作全程无错误。
- 使用 M0 同一 Scene ProjectSession/Metal 捕获，M2 与 M0 的 1600×1000 截图
  仅在底部 Project Browser 临时导入资源名区域有 443 个像素差异（x=461–517，
  y=879–889）；区域外 RGB 完全一致，GPU validation 通过。
- `cargo test --locked -q -p cell_editor --lib -- --test-threads=4`：579 通过、0 失败、
  28 ignored，198.71 秒；`render` 库测试 125 通过/15 ignored、设备域测试 2 通过。
  上述测试和浏览器示例不证明真实项目的首帧或长尾编辑响应达标。
