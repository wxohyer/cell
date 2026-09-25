# Cell Editor 模块化 M5：文档 Host 装配收薄

2026-09-25。承接 [M5 Browser](cell-editor-modularization-m5-browser-2026-09-25.md)。
仍以 [M0 当前运行 UI](cell-editor-modularization-m0-baseline-2026-09-25.md#运行界面与交互基线)
为唯一外观基准。

`editor_ui_shared::EditorModuleRegistration` 提供编译期路由描述；Blueprint、UI、Scene
和资源预览各自贡献类型匹配及展示信息。App 的 `EditorRegistry` 只按贡献顺序装配、查询，
兜底由 Asset Preview 提供。匹配仅读取当前 Catalog 资源类型/路径，不打开文档、不授予权限。
新增资源预览类型时，其路由描述、文档视图与只读测试应在预览前端完成，再由 Shell
装配注册，不增加另一个作者写入入口。

`asset_preview::PreviewDocument` 封装 Model、Material、Effect、Prefab 的创建、同步、
输入、动画、只读渲染、工具条、帧需求和反馈；`EditorDocuments` 的 Surface 从四个
预览分支收敛为一个 Preview 分支。Shell 仍保留 Scene/UI/Blueprint 三种编辑器
Surface，以处理其不同的作者 Draft、焦点、平台任务和回执。此 Host 类型化分发
只属于视图装配，不拥有第二份作品正文；完全替换为动态视图生命周期端口尚未完成，
不能因此称 `cell_editor` 已仅有启动代码。M6/M7 要按真实性能和输入测试决定
进一步分拆，而非为消灭 enum 牺牲当前响应或引入运行时反射。

验证：`asset_preview` 70 通过/5 ignored、`editor_ui_shared` 1 通过，EditorRegistry
路由 1 项与文档 Tab/分屏 13 项通过。Cell Editor 全量库 279 通过/19 ignored。
M0/M5 同一 Metal/1600×1000 夹具的 Blueprint/UI PNG 字节一致；Scene 仅
临时导入资源名两处文本区域共 503 个像素不同，排除后其余 RGB 完全一致，
GPU validation 通过。`cargo check --locked --target wasm32-unknown-unknown -p cell_editor`
及格式/文档/依赖检查通过；真实 Native/Web 长尾单列 M7。

### 2026-09-25 追加：Scene Inspector 展示状态归位

在 M7 审查剩余所有权时，将 Scene 三轴输入的本地 `TransformDraft` 与材质槽
展示身份、选项/pin 投影移至 `scene_editor_frontend::inspector_transform` 和
`inspector_material`。`SceneUi` 继续作为 app 的授权/平台适配器：它取得当前
ProjectSession 快照、设置既有 Widget，并把确认动作交给唯一 Project Command；
前端展示模型不持第二份作品正文或历史。此切片缩小了 app 的领域展示规则，
但 app 的 `SceneUi`、`EditorDocuments` 与 `ProjectController` 仍较大，
Host 收薄退出条件尚未全部满足。

### 2026-09-25 追加：通用 Asset 文档生命周期

通用 Asset/图片文档现也由 `asset_preview::AssetDocument` 构建并接入同一个
`PreviewDocument`。缩放、旋转、背景切换与工具条高度都归预览前端；Shell
只把授权后的 `ImagePreview` 与错误通过 `PreviewProjectPort` 提供、管理 Tab 和
布局。`PreviewDocument::image()` 对纯 UI Canvas 返回 `None`，Host 只登记实际
外部 GPU 图像；非图片资源仍走 Asset 兜底，不改变路由或假装其具备图像。
`EditorDocuments` 删除了 `Surface::Asset` 和单独的图片动作入口。动态文档
生命周期和 Scene/Blueprint/UI Host 剩余状态仍未全部下沉。
`asset_preview` 71 项通过/5 ignored，图片 Tab 13 项与 `cell_editor` 全量库
280 项通过/20 ignored；Web wasm 检查通过。静态 Web 构建中导入
`fixtures/import-checker.png`，双击打开、原始尺寸 100%、放大至 125%、
右旋至 90°，切换 Blueprint Tab 再切回仍保持 125%/90°。

### 2026-09-25 追加：Blueprint 文档工具条归属

`blueprint_editor_frontend::document::BlueprintDocument` 现构建原画布、
`EditToolbar` 六个原按钮和运行状态 Label，且只接受 Shell 提供的
`BlueprintToolbarState` 展示值。按钮 ID/命令归该前端的单文档实例；
`EditorDocuments` 只装配该实例，作者图仍在 `blueprint_editor`/ProjectSession，
确认和回执路径未复制。此切片保持现行按钮顺序、尺寸与字体，并不声称
动态图属性字段已经声明式化；宿主 `ProjectController` 仍待进一步收薄。
`blueprint_editor_frontend` 133 项通过/1 ignored，应用 Blueprint 16 项与文档
Tab 13 项通过；实际 Metal/1600×1000 捕获的工具条 520×60 像素区域与
[M6 当前运行截图](evidence/cell-editor-modularization-m6/blueprint-inspector-m6.png)
裁剪后的 PNG 字节相同，GPU validation 通过。
`cargo check --locked -p cell_editor --target wasm32-unknown-unknown` 通过；
`cargo test --locked -p cell_editor --lib --quiet` 为 280 项通过、20 项显式忽略，
格式、文档、依赖政策和 diff 检查通过。
`trunk build` 后在 `http://127.0.0.1:8080/` 打开 Web 测试项目、创建并打开蓝图，
工具条六项及状态 Label 均显示；当前构建的浏览器 error/warn 日志为空。

性能用改动前 `b39e768c` 与改动后 `83fbb9fa` 的原生测试二进制，在同一
Apple M4/Metal、debug smoke、200 节点、每场景 12 帧预热与 60 帧采样下
交错运行十对。[原始 JSON](evidence/cell-editor-modularization-m5-blueprint-toolbar/)
保留逐帧计时。各对相对变化的中位数如下，负值表示缩短：

| 蓝图场景 | CPU P95 | CPU P99 | 输入至 GPU 完成 P95 | 输入至 GPU 完成 P99 |
| --- | ---: | ---: | ---: | ---: |
| 适应视图 | +0.59% | +0.20% | -0.30% | -1.26% |
| 1:1 局部 | +0.13% | -1.16% | +0.00% | -0.51% |
| 鼠标拖动 | -0.65% | -2.25% | -0.50% | +0.91% |

十对中两版的鼠标拖动场景均无 CPU 帧超过 10 ms。单对结果波动较大，
十对中位数落在约 1% 内，未发现稳定退步；这是离屏设备完成时间，
不能代替真实窗口的输入到显示延迟。

### 2026-09-25 追加：Scene 显示设置归属

将仅影响当前视口的显示设置控件、字段解释、参数范围校验与单视图状态回显从
`cell_editor` 移到 `scene_editor_frontend::scene_display`。App 仍持有活动 Scene
的 `ScenePreview` 与文档 Tab；前端返回 `DisplayIntent`，Host 继续通过既有
`DisplayRequest`/`ResourceDemand` 更新可丢弃的预览资源，不进入 Project Command。
迁移保留原 Widget 树、ID 和现有深色 Workbench 外观，以运行中的界面为基准。
`scene_editor_frontend` 库测试 22 项通过、1 项显式忽略；应用只读显示设置
回归 1 项、文档 Tab/分屏 13 项通过。`cell_editor` wasm 目标编译通过；
完整 Scene Workbench 的 [Metal 当前截图](evidence/cell-editor-modularization-m5-host/scene-display-current.png)
通过 GPU validation，显示设置仍在原视口右上位置，Inspector 和工具条
保持当前运行界面的结构。
`trunk build` 后在 Web 测试项目新建并打开 Scene，展开右上“显示设置”看到
原预设、着色与直接光控件；当前构建的浏览器 error/warn 日志为空。

### 2026-09-25 追加：Scene 文档工具层装配

`scene_editor_frontend::scene_document_view::SceneViewParts` 现负责创建现行
Scene 视口、工具条、时间轴、变换/导航锚定控件及显示设置层，并把稳定 Widget ID
和命令映射交给 Host。`EditorDocuments` 不再逐个列出 Scene 按钮、图标、大小与锚点；
仍持有唯一文档 Tab、`ScenePreview`、资源图像和 ProjectSession 回执。
两个 Scene 文档的工具 ID 独立；主工具条及锚定条共 28 条命令。迁移不改
原控件树和工具区域命中，以当前运行 Workbench 为视觉基准。
`scene_editor_frontend` 23 项通过、1 项显式忽略；`cell_editor` Scene 49 项、
文档 Tab/分屏 13 项通过，wasm 目标编译通过。
Metal 全 Workbench 场景截图测试通过；将本次截图与前一提交的
[Scene 当前运行截图](evidence/cell-editor-modularization-m5-host/scene-display-current.png)
按同一 1600×1000 像素解码后比较，主工具条 87,600 像素及显示设置条
9,735 像素逐像素一致。真实 macOS 窗口仍需解锁后验收。
最新 `trunk build` 后在 Web 测试项目重新打开 Scene，工具条、时间轴、
变换/导航锚定控件及显示设置条均正常出现；当前构建无新增浏览器 error/warn。
