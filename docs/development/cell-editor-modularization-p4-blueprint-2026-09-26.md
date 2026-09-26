# Cell Editor 补全施工 P4：Blueprint 声明式文档切片

承接 [P3 稳定动态字段基础](cell-editor-modularization-p3-2026-09-26.md)。
P4a 将 Blueprint 的实时文档视口和当前六项主工具声明在
[`frontend/blueprint/ui/document.eui.xml`](../../frontend/blueprint/ui/document.eui.xml)。
文档使用现有 `ViewportTools` 的 Content/ToolLayer，BlueprintCanvas 是保留
原始绘制和手势的专用叶。`BlueprintDocument` 按当前 UiScene 主题从缓存解析模板
构建每个 Tab 的独立 Widget/命令映射，Host 保留模板元数据并在主题切换时一起更新。
按钮标签、图标、顺序和锚点直接在 XML 阅读，沿用 `EditToolbarButton` 原样式。

当前 Apple M4/Metal、1600×1000 夹具通过 GPU validation。P0/P4a 同一图像中
Blueprint 工具栏 23,040 像素、整个编辑视口 621,256 像素及右侧 Inspector
283,200 像素逐像素一致。另有按文档实例隔离的按钮 ID/命令映射回归。
`blueprint_editor_frontend` 133 项通过/1 项显式忽略、`cell_editor` Blueprint
16 项和文档 Tab/分屏 14 项通过，wasm 目标编译通过。

本切片没有改节点/Pin 作者状态、运行或持久化规则。Blueprint Hierarchy、
节点库、节点族 Inspector 字段仍需从保留式手绘迁至声明式模板，并接入 P3
稳定动态行机制；P4 不能因文档工具栏已声明而标完成。真实 Native/Web 手势、
IME/焦点与长尾响应仍按最终门禁分别验收。

## P4b Blueprint 层级树投影

Blueprint 前端的 [`hierarchy::roots`](../../frontend/blueprint/src/hierarchy.rs)
从作者图构造节点 TreeNode，保留节点序号、完整 NodeId、节点族副标题和
原图标引用。app 不再定义 Blueprint 专属树投影，只装配活动文档侧栏。
纯投影、应用层级 6 项、Blueprint 交互 16 项及 wasm 编译通过。
公共 TreeView 与节点族 Inspector 仍需后续纵切。
