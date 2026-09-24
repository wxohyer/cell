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
