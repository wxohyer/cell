# cell_ui

`cell_ui` 拥有平台无关的 UI 持久身份、节点/有序父边、布局 Slot 值、资源组合值和运行树数据。
不依赖 Project、编辑器、EUI、Widget、渲染或窗口；当前依赖只有 `cell_id`、
`blueprint_definition` 与 serde。运行树是内存 DTO，发行 codec 在发布容器阶段接入。

资源引用是类型参数：作者适配使用 `ProjectDomainAssetReference`，发布/运行适配可使用
经过验证的只读发行引用。实例 ID、精确引用及构造 ABI 都保持完整，不通过名称猜测身份。
节点、Slot 与组合模型只有一份实现，`ui_editor` 使用类型别名及重导出。

`runtime::validate_structure` 是作者与运行适配共用的有界树校验：检查根、节点身份、
唯一名称、有序单父边、可达性、循环、深度和文本/属性数量预算。它不检查控件类型、CSS、
Slot 数值及控件子项规则；这些继续通过 EUI 正式注册表和布局校验完成，避免复制控件语义。
调用者须同时验证来源资源、公开 Slot、绑定、实际编码字节预算及 EUI 语义后才能运行。

本阶段 `ui_editor::LayoutDocument` 仍是作者侧组合外壳，持有行为附件、作者 codec 和 Project
命令；现有严格格式、字段顺序、两空格编码与稳定 ID 保持。EUI 构建/变更方法、Slot 数值转换
与 CSS lowering 暂留作者适配器，后续共享 Player UI 阶段再按制作转换与运行物化拆分。
本模块不提供另一条作者写入、保存、历史或 ProjectSession 路径。

验证由统一测试任务执行：

```bash
cargo test --locked -p cell_ui
cargo test --locked -p ui_editor
cargo check --locked -p cell_ui --target wasm32-unknown-unknown
```

设计及迁移范围见[运行器设计](../docs/architecture/cell-player-and-release-design.md)与
[分阶段计划](../docs/development/cell-player-refactor-plan.md)。
