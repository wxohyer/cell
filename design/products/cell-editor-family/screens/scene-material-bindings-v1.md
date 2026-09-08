# Scene 材质绑定属性区 v1

- 状态：`implemented`（运行与视觉验证见本批开发证据）
- 日期：2026-09-09
- 目标：Cell Editor 现有深色 Inspector；Desktop 与 Web 共享 XML/CSS
- 视觉基线：[编辑器家族](../README.md)、[设计系统](../../../../docs/product/ui/design-system.md)
- 领域语义：[场景编辑](../../../../scene_editor/docs/scene-editing.md)

![材质绑定的可写、未启用与只读状态](scene-material-bindings-v1.png)

## 设计与实现

保留现有对象名、三行位置输入与底部 Project Browser，不改变工作台布局。
在位置输入下方增加“材质绑定”：槽位、材质、固定版本与来源说明。
使用既有 color.surface / field / border / text / muted / accent，字号延续紧凑的 11 px。
实际界面使用 EUI Select、Checkbox 与 Button；此 PNG 是生成的视觉参考，不作为运行时位图。

槽位显示对象/Renderer/序号，选择值保存完整稳定目标。材质可选继承、无材质或项目已保存
Material；固定版本保留精确 pin。状态行说明覆盖范围，来源与当前效果分开显示。
原始 ID 不作为主体标签；固定版本仅显示缩短的版本标识。

旧 Scene 显示“启用材质覆盖”，按钮附近说明保存内容与草稿备份、旧撤销历史归档。
只读、忙碌、过期快照和失败预览禁用修改；超出列表预算显示错误。
属性区可以滚动，避免窄窗口时内容被底部 Project Browser 遮挡。

实现入口：`app/cell_editor/ui/cell_editor.eui.xml`、同目录 CSS 与
`app/cell_editor/src/scene_ui.rs`；数据与正式写入归 ProjectController / scene_editor。

## 生成提示词摘要

Match the existing Cell dark, compact Inspector. Show three side-by-side states of the same
material-binding panel: enabled, before explicit enablement, and read-only. Keep the object
name and three position rows. Add a stable material-slot select, a Material select with
inherit / no material / project material, a pin-current-revision checkbox, source and effective
material labels. The enablement state explains saved and draft backups and archived prior
undo history. Use existing dark surfaces, fine borders, muted labels and cyan emphasis.
Do not add cube icons, static toggles, marketing copy or a new editor shell. Gray out position
and material controls in the read-only state.

生成后对初稿移除了额外立方体与 Static 控件，并统一只读状态；本页只保留最终参考稿。
