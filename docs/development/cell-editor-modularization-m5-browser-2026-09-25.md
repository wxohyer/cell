# Cell Editor 模块化 M5：Project Browser 前端

2026-09-25。当前 UI 的颜色、面板位置、树和缩略图卡片仍以
[M0 运行截图](cell-editor-modularization-m0-baseline-2026-09-25.md#运行界面与交互基线)
为准；本阶段不按旧设计图更换 Browser 外观。

`frontend/resource_browser` 持有资源意图到统一 Project Command 的映射、Browser
目录查询投影、版本化停靠/导航/选择状态编码，以及当前可见 AssetId 兴趣抽取。
`BrowserProjectPort` 只允许 Host 授权解析当前目标、执行同一 Project Command、
处理外部刷新或打开预览。没有 GUI 专属写入、第二份 Catalog、持久化或任务线程。
`cell_editor` 保留系统文件选择器、Workbench 停靠、Tab 激活和单一 ProjectSession；
`eui_components::ProjectBrowser` 与 `eui_project` 继续分别负责 Widget 和只读目录投影。

项目外 `.cellpack` 导入导出、文件夹拖放和场景资源放置仍通过原有 Host 适配，
没有建立新的入口。缩略图兴趣只遍历 Widget 已判定可见/邻近可见条目，
支持的资源种类、授权读取、生成及磁盘缓存继续由 M4 的 `asset_preview`/Host 负责。

此提交是 M5 的 Browser 子阶段。文档视图生命周期仍由 app 的 `EditorDocuments`
装配和类型化 Surface 分发；后续 Shell 收薄要在不引入第二作者事实、Widget 身份
变化或额外每帧全量反射的前提下替换硬编码创建入口。该项未完成前不能宣称
`cell_editor` 仅剩启动代码。

验证：`resource_browser` 两项纯前端测试覆盖来源隔离、Project Command 路由、
目录投影及状态版本；Cell Editor 浏览器状态两项、文档页 13 项、Scene 拖放区域
10 项通过。Cell Editor 全量库 279 通过、19 ignored；M0/M5 同夹具 Blueprint
和 UI 截图字节一致。Scene 与 M0 的差异仅是临时导入资源名两处文本区域
的 538 个像素，排除这两处后其余 RGB 完全一致；GPU validation 通过。
`cargo check --locked --target wasm32-unknown-unknown -p cell_editor` 及格式、文档、
依赖检查通过。浏览器真实菜单与
长尾交互仍由 M7 验收。
