# Cell Editor 补全施工 P5：UI 声明式文档切片

承接 [P3 稳定动态字段基础](cell-editor-modularization-p3-2026-09-26.md)。
P5a 把 UI 编辑器的实时文档三层结构写入
[`frontend/ui/ui/document.eui.xml`](../../frontend/ui/ui/document.eui.xml)：
`ViewportTools` 内容为原 `UiAuthorCanvas` 叶，顶层 `AnchorPanel` 承载原
`UiAuthorToolbar` 浮动工具叶。`UiDocument` 在当前 Workbench 主题下实例化
已解析模板，每个 Tab 保留独立的控件 ID、作者预览资源和模板元数据；
`cell_editor` 现在只装配该前端文档实例及授权回执。

当前 Apple M4/Metal、1600×1000 夹具通过 GPU validation。P0/P5a 同一画面
中，UI 文档视口 621,256 像素、左侧组件区 170,940 像素、选中 Button 时
右侧 Inspector 283,200 像素逐像素一致。
`ui_editor_frontend` 58 项通过/1 项显式忽略，`cell_editor` 文档 Tab/分屏
14 项、层级操作 6 项通过，wasm 目标编译通过。

## P5b UI 层级拖放意图

UI 前端的 `hierarchy_intent::plan_drop` 从不可变 LayoutDocument 计算同父
重排或跨父放置的精确插入序号，并把根控件不可移动作为类型化结果返回。
app 只解析树条目身份、显示该结果或调用既有 ProjectController 命令；
授权与作者事务仍由 ProjectSession 执行。纯规划回归覆盖向后排序、放入
另一容器、根控件拒绝和自投放；应用层级 6 项及 wasm 编译通过。
共享 TreeView、UI Hierarchy 外壳和其他领域的动作路由尚未全部迁出 app。

## P5c UI 组件树投影归位

UI 前端的 [`hierarchy::roots`](../../frontend/ui/src/hierarchy.rs) 从作者
LayoutDocument 构造 TreeNode，保留根及子节点顺序、完整 UiNodeId、标签和
现行组件图标。原来的 app 内专属投影与对应图标回归一并迁出；app 只将授权
UI 快照交给前端树投影和共享 TreeView。前端树/图标 2 项、应用层级 6 项与
wasm 编译通过。公共 TreeView 的持有和命令路由仍在 Host 收薄清单内。

本切片只声明外层结构：UI 工具按钮仍在 `UiAuthorToolbar` 专用叶内，
Hierarchy/组件库与父 Slot Inspector 的动态字段也待转成可阅读模板；
P5 未完成。真实 Native/Web 输入、IME 与响应长尾仍按各平台门禁验收。
