# Cell Editor 模块化 M3：Scene 前端视图下沉

2026-09-25。Scene 的唯一视觉基准仍是 [M0 当前程序运行画面](cell-editor-modularization-m0-baseline-2026-09-25.md#运行界面与交互基线)。
本切片转移现有组件，不以旧设计图更换视口工具、Hierarchy 或 Inspector 布局。

`frontend/scene` 持有 Gizmo 几何与未确认变换 Draft、浮动工具区、场景静态预览、
动画/特效帧组合、运行时执行会话与渲染视图；其测试随源码迁出。它消费已授权的
`SceneResourceSnapshot`、Host 的 `UiGpuFrame` 和共享 `DeviceResources`，不拥有
ProjectSession、作品文档、Undo 或独立 GPU submit。原 `scene_ui`、
`EditorDocuments` 和 `project_controller` 的 Scene 分支仍是 app 里的平台/项目适配，
后续 M5 应继续收薄；这一步不复制其状态。

Scene 与特效资源预览共同使用的 CPU 解码/绑定与有界包围盒采样已抽成
`frontend/effect_runtime`（`effect_render_shared`）。资源描述符与 bytes 必须先由各自
ProjectSession 路径授权；此模块不查询项目、不创建设备。这样 Scene 前端不会依赖
`asset_preview`，后者 M4 迁移时复用同一个模块。

`scene_editor_frontend` 52 项通过、2 ignored；`cell_editor` 341 项通过、24 ignored。
与 UI 55/1、Blueprint 131/1 合计仍是迁移前的 579 通过、28 ignored。
M0/M3 同一 Apple M4 Metal、1600×1000 Scene 夹具的截图差异只有 Project Browser
临时导入资源名区域的 424 个像素（x=461–515、y=879–889）；其余 RGB 完全一致，
GPU validation 通过。`cargo check --locked --target wasm32-unknown-unknown -p cell_editor`
及文档、依赖、格式检查通过。Web `?cell-scene-demo=create` 实际渲染两个有材质立方体、
地面网格与工具区；启动状态 `ready: true, error: null`，点击 Cube Right 后层级选中、
Gizmo 和 Inspector 回显一致。启动有 1 条现有的帧背压日志，M1 对照版亦有同类日志，
后续 M7 处理。此切片没有独立的真实项目帧时延基线，不能由离屏
捕获耗时推断 Scene 性能不退步；原生窗口、Web 场景切换/保存重开、资源计数与物理
输入仍由 M7 验收。
