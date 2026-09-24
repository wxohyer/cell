# Cell Editor 模块化 M1：目录与共用 UI

2026-09-25。架构合同见[第三版方案](../architecture/cell-editor-refactor-plan-2026-09-24.md)；
视觉参照为 [M0 当前运行画面](cell-editor-modularization-m0-baseline-2026-09-25.md#运行界面与交互基线)。
本阶段只迁所有权与共用装配能力，不改现有 Blueprint、UI、Scene 的可见布局。

## 已迁移的边界

- 三个领域核心分别由 `blueprint_editor/`、`ui_editor/`、`scene_editor/` 迁到
  `editor/blueprint/`、`editor/ui/`、`editor/scene/`，package 名、公共 Rust API 与作者行为不变。
  Workspace 成员、app path 依赖、源码 include 路径、Trunk watch、当前文档链接及审计脚本随迁移更新。
- `frontend/shared` 拥有编辑器展示身份与 `TemplateInstance`。实例在同一个 EUI UiScene
  中挂载根，并保留该模板的命令、绑定与稳定 ID；不持有 ProjectSession 或作者正文。
  `frontend/blueprint`、`frontend/ui`、`frontend/scene` 先接管自身编辑器描述，Shell
  的资源路由仍是唯一入口。画布、Inspector 等现有实现继续由 app 拥有，待 M3 逐域迁出。
  `frontend/asset_preview` 与 `frontend/resource_browser` 只记录 M4/M5 边界，尚未出现第二套运行实现。
- 原 app 私有 `EditorToolbar` 的宽度约束 Widget 移到 `eui_components::EditToolbar`；
  app 仅保留当前按钮外观 helper。`ViewportTools` 兼容原 Content/Tools 输入，并新增
  `Content/ToolLayer/AnchorPanel` 声明式入口：一个可移动 FloatingToolPanel 与多个
  固定锚点工具共用同一 AnchorPanel，保留工具区域的真实边界与输入遮挡。

## 边界与待迁项

M1 的新注册包只有展示描述，不提供第二套 Project Command、Session、文档状态或 GPU
提交。`TemplateInstance` 建立动态子模板保留命令和绑定的合同，尚未替换 Shell 中现有
手工装配代码；M3 接入时须证明同一 Widget 身份下的焦点、Draft、命令回执与保存重开。
专属 Inspector 的字段与 Slot/Transform 设计仍在 M6，必须从当前运行 UI 起稿。

## 验证

本节在 M1 提交前记录具体结果。领域核心测试、EUI 组件测试、cell_editor 库测试、
文档/依赖检查、wasm check 和当前运行画面的像素对照分别报告；任一项失败不得用
编译通过替代。离屏图像与性能数值只代表对应入口，原生窗口和浏览器交互仍单列。

- `cargo check --locked -p cell_editor -p blueprint_editor -p ui_editor -p scene_editor`：通过。
- `cargo check --locked --target wasm32-unknown-unknown -p cell_editor`：通过；
  `cell_project` 的既有未使用字段警告仍在。此项是编译证据，不替代浏览器运行。
- `trunk serve --address 127.0.0.1 --port 8080` 按迁移后的 `editor/`、`frontend/`
  watch 路径构建成功；浏览器空工程首帧显示当前 Workbench，启动状态
  `ready: true, stage: ready, error: null`。三域 Web 项目编辑尚待 M3/M7 实测。
- `cargo test --locked -q -p cell_editor --lib -- --test-threads=4`：579 通过、0 失败、
  28 ignored，207.44 秒。`eui_components` 235 项、`editor_ui_shared` 1 项、UI 领域及
  Scene 领域相关测试也通过。Scene 的操作数旧断言 19/18 已随现有 23/22 操作校准，
  原断言与当前 schema 不符，并非迁目录引入的行为变化。
- M0/M1 同一 Apple M4 Metal、1600×1000 和相同夹具重跑的 Blueprint、UI 两张 PNG
  字节完全一致（`cmp` 返回 0）。Scene GPU 捕获也通过；与 M0 截图的差异仅有底部
  Project Browser 临时导入资源名称区域的 346 个像素（矩形 x=461–515、y=879–889），
  排除这一由临时资源 ID 决定的文本区后，RGB 像素完全一致。对照不代表原生窗口交互已验。
- [Blueprint 五组交错性能样本](evidence/cell-editor-modularization-m1/blueprint-pan-paired.json)
  使用 M0/M1 各自编译的库测试二进制，Apple M4 Metal、相同 dev/test 配置，
  每组 12 帧预热、60 帧采样。三个场景的输入至 GPU 完成 P95 配对变化中位数分别为
  -0.2%、+0.1%、-1.0%；CPU 帧 P95 为 +2.0%、-1.9%、+1.3%。单组出现双向
  长尾波动，fit 场景 M1 某组 CPU P99 到 13.96 ms，M0 另两组到 8.96/10.90 ms。
  这些数据没有显示持续性的 GPU 回归，也不足以证明真实窗口端到端 P99 达到 M7
  的不退步门禁；UI/Scene 编辑动作、资源加载与浏览器性能仍待按同项目比较。
