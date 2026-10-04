# ui_editor

`ui_editor` 是平台无关的 UI 作者文档与 Project Adapter。当前唯一正文采用完整资源组合结构：
必填 `format_generation = "cell-baseline-1"`、`schema_id = "cell.ui"`、`schema_version = 1`。
缺失标识、错误领域、旧版本及未知字段均拒绝；旧项目重新创建，不提供格式升级或转换。

`UiProjectAdapter::new/default` 新建当前格式，`encode_layout/decode_layout` 使用同一严格编码。
JSON 使用两空格缩进；紧凑的当前 JSON 可以读取，字段、节点顺序与持久身份在重编码后保持。
编码后的实际字节仍须满足预算。XML/CSS 属于 EUI 构建协议，不属于旧作者文档兼容入口。

## 作者结构与布局

`layout_document::LayoutDocument` 保存稳定 `UiNodeId`、根节点、标题、CSS、公开 Slot 与行为
`attachment`。节点内容使用严格 `Builtin / ResourceInstance`。有序 `ChildLink` 唯一保存
`StoredSlot` 及调用方公开 Slot 身份，根节点没有 incoming Slot；没有另一套持久位置或尺寸。
新建文档使用 `OverlayPanel` 根节点，根尺寸来自预览宿主。

支持 Anchor、Overlay、Linear、Grid/UniformGrid、Dock、Wrap 与单内容边。
`slot_inspector` 发布稳定字段及解析校验，同一注册表约束 Palette、创建、父边布局与提交。
Grid 每格一个子项，Dock 每区域一个子项；重排保留显式位置。
单内容容器通过 `ui.widget_replace_content` 一次候选替换整棵子树，Undo 恢复完整旧内容。
`ui.properties_set`、批量布局、删除、复制、重排和重设父级均发布一次完整 Project Diff。

`author_commands::UiAuthorCommandPlan` 纯构造完整引用与语义参数；GUI、Agent、CLI 经
同一 `ProjectCommand::ApplySemanticAction` 执行。ProjectSession 管理工作副本、修订、权限、
事务、历史、保存和故障恢复。Editor 不拥有第二份作品或持久化入口。输入与 Draft 契约见
[强制契约](../../docs/architecture/editor-interaction-command-contract.md)。

字体单字段缓存仅是有界派生投影：保留当前 typed node、attachment、公开 Slot 与资源引用。
确认时编码完整候选，不把编码或发布宣称为常数时间；失败保留上次合法候选。

## 资源组合与公开 Slot

`ResourceInstance` 保存稳定 `UiInstanceId`、真实 UI AssetRef 与公开 Property 构造覆盖，
保留精确 pin，不复制来源树。`public_slots` 用稳定 `UiPublicSlotId` 指向实际本地容器；
调用方内容仍是父文档节点，通过 `ChildLink.public_slot + StoredSlot` 连接。
Single Slot 保留真实容器的必需默认空面板；Multiple Slot 追加内容，Grid/Dock 冲突整体拒绝。

正式操作包括资源实例创建/重绑定、构造 Property 设置、公开 Slot 声明/删除及内容挂载/卸载。
授权 Project descriptors 校验真实接口来源、资源种类、精确 revision、构造 ABI 与组合循环。
构造签名缓存只用于验证，不能代替授权声明来源。资源嵌套最多 32 层；作者正文最多 8 MiB、
10k 节点、depth 128，公开槽与每实例构造参数最多 256。

`to_ir` 返回本地 Builtin IR、来源映射和独立装配计划。资源 anchor 降级为空 OverlayPanel，
调用方内容独立降级；真正实例、运行装配、焦点与挂载事务属于 Frontend/应用组合根。

## 行为附件

唯一持久行为来源为 `BehaviorAttachment` 的 Inline/Shared 定义及稳定 `BehaviorSlotId`。
`EmbeddedBehavior` 只作为纯组合 helper；正文不接受旧 `behavior` 字段。
Shared 图/变量编辑进入真实 Library，Slot 编辑写宿主；`behavior.extract_shared` 经
`ProjectCommand::ExtractDomainArtifact` 一次创建真实 Library 并更新来源，Undo 同时恢复两项。
绑定私有 Widget 的外观子树复制仍拒绝逻辑闭包；删除/替换退休目标映射并保留定义与 Handler。

`behavior::UiBehaviorHost` 与实际 EUI WidgetDescriptor 共用事件能力与 typed payload 验证：
`ui.mount/unmount` 为所有者事件；`ui.activate` 为无参激活；`ui.value_changed/submitted`
支持 TextInput String、Slider/InputNumber/ProgressBar Number、Checkbox/Switch Bool。
密码值事件保留作者输入端口，但运行安全宿主尚未接通，能力查询明确标记不可运行。
能力查询描述当前支持事件，不发布旧 schema/epoch 或迁移入口。

## 复制、身份与验收

`LayoutFragment` 唯一当前 wire 同样使用 generation，`schema_id = "cell.ui.fragment"`，版本 1，
保存 typed node、外部资源引用、公开 Slot 与调用方边。粘贴重新分配节点、实例、公开 Slot 身份，
适配目标父边布局并保留 CSS 有效外观。源文档不存在后仍可粘贴；身份不依赖名称或 Revision。
全资源/包复制经完整 `ProjectDocumentIdentityMap` 重映射资源、Slot、定义与精确 pin；缺少内部
revision 映射明确拒绝，不降级为浮动版本。

```bash
python3 scripts/check_environment.py
cargo test --locked -p ui_editor
cargo check --locked -p ui_editor --target wasm32-unknown-unknown
```

运行预览接入见 [UI Frontend](../../frontend/ui/README.md)，统一编辑入口见
[Cell Editor](../../app/cell_editor/README.md)。
