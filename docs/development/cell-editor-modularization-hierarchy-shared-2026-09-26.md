# Cell Editor 补全施工：层级展示机制归位

承接 [Scene](cell-editor-modularization-p2-scene-2026-09-26.md)、
[Blueprint](cell-editor-modularization-p4-blueprint-2026-09-26.md)与
[UI](cell-editor-modularization-p5-ui-2026-09-26.md)各自的树投影和拖放意图。
原 app `hierarchy_views.rs` 的通用 TreeView 适配现位于
[`frontend/shared/src/hierarchy_tree.rs`](../../frontend/shared/src/hierarchy_tree.rs)：
保留选择、键盘/指针、拖动位置、重命名和稳定 WidgetId，并只输出带原上下文的
展示意图。它不执行 Project Command、不持作者文档或独立历史。app 通过原
`hierarchy_views` 模块别名装配共享控件，避免同阶段改动所有调用方。

三域的树行投影和放置请求由各自前端生成；app 仍负责当前活动文档、权限、
统一命令提交及晚到回执。共享模块仅使用 `ProjectRevision` 作为过期输入
身份，未取得可写 ProjectSession。新增正式依赖边和理由已写入工作区政策图。

`editor_ui_shared` 19 项、`cell_editor` 层级 6 项与文档 Tab/分屏 14 项通过，
wasm 目标编译及依赖政策检查通过。结构性迁移没有改层级控件树或外观。
前端自己的 Hierarchy 容器/搜索/状态模板、Inspector 的动态字段和
app 剩余跨域动作分发仍是待完成项；本阶段不代表 Host 已全部收薄。
