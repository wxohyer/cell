# ui_editor

`ui_editor` 是 EUI 作者文档模型与项目适配层，不持有窗口或运行时 Widget。它从旧
`app/cell_ui_editor` 提升而来，拥有稳定 `NodeId`、层级、属性、布局、绑定和 XML/CSS 编码；窗口、
Workbench 布局和 GPU 预览仍属于应用层。

## 容器布局文档

`layout_document` 提供 schema 3：节点保存内容和容器属性，有序 `ChildLink` 唯一保存
`StoredSlot`，不再重复保存位置与尺寸。作者支持 Anchor、Overlay、Linear、Grid（含
UniformGrid）、Dock、Wrap 和单内容边；Palette、创建参数与校验由同一注册表能力筛选。
`slot_inspector` 从同一 `StoredSlot` 投影稳定字段 key、中文标题、显示值和编辑类型，
覆盖宽高/边距/对齐/Anchor/Dock 等父容器特有参数；根节点没有 incoming Slot，
前端只对真实子边调用该投影。`parse_slot_field` 按同一稳定 key 解析与校验
单字段候选；前端负责冻结编辑租约，ProjectSession 仍负责完整文档与批量提交。
字段身份不以标题或作者 Revision 命名。
新增 Slot kind 是 schema 3 的严格扩展；旧读取器会拒绝不认识的 kind，不会静默丢失参数。

正式作者入口新建文档时使用 `OverlayPanel` 作为根节点。Overlay 子项通过同一个
`StoredSlot` 保存四边边距（运行时对应 `OverlaySlot` 的 item margin / UMG Padding）以及
水平、垂直对齐；根节点没有 incoming Slot，尺寸由预览宿主提供。

Grid 每格一个子项，行列坐标由父边唯一持有；重排不会改变显式坐标。
UniformGrid 的 `columns` 决定新建、重置时查找空位的行宽，不重排已有坐标。
百分比要求明确的 `cell-size`。Dock 每区域一个子项，`fr` 保持逐步剩余区域比例；
Center 固定剩余区域，持久参数为 size=0、min=0、max=None、resizable=false。
容器 `attribute.*` 可用 Null 删除覆盖值，但删除后整个文档仍须合法。

`UiProjectAdapter::layout_authoring()` 启用新建 schema 3 和显式 schema 2→3 迁移。
`new/default` 及原 `encode/decode` 保持旧 schema 2 API；普通保存不切换格式。
编码、重开和提交均校验预算、身份、树、Slot、CSS 与实际 builtin 构建参数。
自定义作者控件尚未提供完整属性 schema 时拒绝写入。

`author_commands::UiAuthorCommandPlan` 从 UI 资产身份和编辑参数纯构造批量
`ui.layout_set`、`ui.widget_delete` 的目标及语义参数；Host 继续补请求 ID、
当前作者修订和权限上下文，并经同一个 ProjectSession 提交。规划不持有
Widget、Session 或第二份作者文档。其它 UI 命令尚待沿此边界逐步迁入。
同一规划入口也负责复制集合的根过滤、层级重排与重设父级的完整身份和
顺序参数；这些操作不再由 app 拼接语义参数。

批量 `ui.layout_set` 的 `ui.edits` 与单项 `ui.slot` 互斥，批量删除使用 `ui.nodes`。
所有目标必须属于同一文档并带当前 revision，一次批量修改只生成一条历史；失败保留原字节。

schema 3 的 `ui.widget_replace_content` 原子替换 Single/OptionalSingle 内容容器的
整个子树，解决严格单子约束下不能先删除再添加的问题。目标必须有 Content 子边合同；
参数仅为 `ui.widget_kind`（现有 Palette 类型）与可选 Text `ui.name`，必须保留当前作者
revision。服务器生成新 ID，新内容若为 Single 控件则附带默认 AnchorPanel。
旧内容及其后代全部进入删除 Diff，一次 Undo 恢复；容器本身的 ID、属性、父边布局和
文档样式保持。名称、类型、身份或预算校验失败保留原文档。领域描述标记 schema 3 only；
旧 schema 2 节点不提供该 affordance，执行明确拒绝，不隐式迁移。
该命令不接收片段、节点正文或行为属性，GUI/Agent 均通过同一领域 Command 使用它。

schema 3 的 `ui.properties_set` 提供多节点、多属性的原子修改，纯规划入口为
`author_commands::UiAuthorCommandPlan::properties_set(asset, Vec<UiPropertyEdit>)`。
`UiPropertyEdit` 保存 `node`、`property`、`value`；计划生成完整 `ui.widget` 引用，Host
保留原 ProjectRevision 和作者 `expected_revision` 后经 `ProjectCommand::ApplySemanticAction`
提交。CLI 使用相同协议；领域发现 schema 和节点 affordance 均发布此操作，旧 schema 2 不发布。

参数只接受 `ui.edits` 列表，每项必须恰好包含 `ui.node`（完整 Reference）、
`ui.property_name`（Text）与 `ui.property_value`。`name` / `text` 的值为 Text，
`visible` 为 Bool，`attribute.<key>` 为 Text 或 Null（删除覆盖）；属性参数沿现有
单属性校验，数值样式使用已有声明式文本表示。最多 256 项，编码后的参数最多 64 KiB。
同一节点／属性重复、跨资产／过期引用、行为参数 `bind*` / `on*` / `command*` 和
绕过层级或 Slot 的字段均整批拒绝；结构修改仍使用独立正式操作。
批次先完成所有身份、形状和预算检查，再复用 `LayoutPropertyDelta` 形成一个候选，
最后统一校验完整文档与 builtin 构造参数，因此支持交换节点名称等合法最终态。
任何后项失败不产生部分修改；成功返回完整正反 Diff、一次 Project 历史。
`ui.widget_clone` 复制完整子树，重新生成持久 ID 并分配全文件唯一的 `_copy` 名称；
Grid 与 Dock 的新父边使用空单元/区域，内部子树的 Slot 保持。旧 schema 2 的发现结果
不发布该操作。复制、重排和重设父级的正式应用入口见 [Cell Editor](../../app/cell_editor/README.md)。

基础剪贴板使用独立版本的 `LayoutFragment`，提取是只读查询；片段保存复制时的有序子树、
属性、根边 Slot 和样式来源，不要求源节点在粘贴时仍然存在。作者根节点排除，重叠选择
按最外层子树去重并保持文档顺序。`ui.widget_paste` 接受 `ui.fragment` JSON 文本（最多
8 MiB），与兼容的 `ui.source` 引用参数互斥；`ui.widget_duplicate` 接受 `ui.nodes` 完整
引用集合。两个操作均分配全新身份和唯一名称，整个批次只发布一次事务。粘贴保持兼容的
根边布局，父容器类型变化时使用目标默认 Slot；Grid/Dock 依次分配空位，容量不足整体拒绝。
旧 schema 2 不发布这些片段操作。

片段样式通过 EUI 的 CSS 解析器解析为每个副本的属性覆盖，保留 `token(...)` 表达式及原
属性的优先级，避免新名称导致 `#id` 规则丢失。粘贴不合并整份源 CSS，因此不会修改目标
已有节点的样式。目标 CSS 若引入源节点未具备的额外属性，整个粘贴明确拒绝；不会静默改变
外观。平台剪贴板信封负责同项目、同领域的传输限制；取消、写剪贴板失败与文本输入抢占
由正式应用输入/Host 处理，剪切成功后仍通过原有批量删除 Command。
来源 key 与 XML id/name 分离，`to_ir` 直接生成声明式树及 NodeId 来源映射。
实际预览和几何租约由 [UI 前端预览宿主](../../frontend/ui/src/author_preview.rs)持有。

迁移复用项目的保存/草稿双镜像、备份和历史屏障。Canvas 增加稳定身份的单一内容容器，
Panel 转为 AnchorPanel。原 ID、名称、样式来源和小数保留；无法等价的 Panel 装饰、
Canvas 动态参数、外部尺寸冲突或新增包装节点的样式污染返回具体字段诊断，不覆盖原资源。

## 项目事务边界

- `UiProjectAdapter` 支持 widget create/delete/reparent/reorder、property set 和 binding set；
- Action 校验当前资产、引用类型和完整路径；绝对排序使用移动插入，保留其余兄弟顺序；
- 完整语义投影包含有序 children、原始属性键、文档标题和样式，Diff 使用公共比较器；
- 编码工作副本由 `ProjectResourceSession` 保存，所有操作与 Explorer 共用一个 HistoryState；
- 提交同时验证 EUI XML/CSS，并发布 Content、Blob 与 AssetRevision；
- `EditorModel` 不再拥有快照 Undo/Redo，旧方法固定返回 `false`；
- 旧 `cell_ui_editor` 的直接保存入口已禁用，只保留视觉/行为验证用途。

作者节点使用 `UiNodeId` 类型化 UUID；schema 2 编码不再保存可重用数字计数器。
旧格式通过[项目领域迁移](../../docs/architecture/project-domain-migration.md)升级；
复制为保存基线和草稿中的同一节点派生相同的新身份。

运行验证：

```bash
cargo test --locked -p ui_editor
cargo check --locked -p ui_editor --target wasm32-unknown-unknown
```

授权查询和审阅后应用使用[项目领域发现端口](../../docs/architecture/project-domain-discovery.md)，
查询读取当前草稿，领域适配器不建立独立历史。

## 内嵌行为文档（schema 4）

`UiProjectAdapter::behavior_authoring()` 是显式开启内嵌蓝图的作者入口：新建 schema 4，
迁移 schema 2/3 到 4，新建/显式迁移目标要求 Project 格式 epoch 9（basic 行为正文最低 8）。`layout_authoring()` 继续新建 3、
迁移 2→3；`new/default` 继续新建 2。普通加载、布局/属性/字体编辑、保存不会自动升级，
旧 schema 2/3 文档仍要求原来的 epoch 3。格式升级通过
[Project 迁移屏障](../../docs/architecture/project-domain-migration.md)发布保存与草稿双镜像，
保留迁移备份、原有稳定节点身份，并归档之前的历史。

schema 4 在同一 `LayoutDocument` 内可选保存 `behavior`，采用
[共享定义与作者操作](../blueprint/README.md)的 `EmbeddedBehavior`：纯蓝图定义保存图、变量、
声明事件、接口和处理器；Slot 保存宿主资源引用、同文档 Widget 目标和实例初值。
不存在行为时不编码该字段。已有层级、父边 Slot、CSS、字体覆盖和行为共同参与完整校验；
单属性、批量、字体缓存、结构操作与保存重开保留整份行为。未知内嵌字段明确拒绝，
不会通过解码再编码静默删除新版本信息。

正式操作仍经 `ProjectCommand::ApplySemanticAction`：`behavior.ensure`、`behavior.remove`、
`behavior.event_handler_ensure` 和共享的图/变量/接口/绑定操作。完整查询仍使用 `cell.ui`
header，并发布 `behavior.owner` 及共享 `blueprint.*` 节点、属性、引用与操作；Diff 和逆 Diff
比较完整候选。处理器创建是一次事务，重复创建同一宿主事件/目标不会复制处理器；
无权限、过期修订、外国目标、不支持的能力及任何候选校验失败均保留之前已确认的字节。
作者模型不读取运行时 Widget；运行执行与宿主事件派发由应用组合层接入。

事件目录由 `behavior::UiBehaviorHost` 与真实 EUI `WidgetDescriptor` 共用验证来源：

| 宿主事件 | 目标 | 参数 |
| --- | --- | --- |
| `ui.mount` / `ui.unmount` | 行为所有者；不带 Widget | 无 |
| `ui.activate` | 声明 Activated 能力的 Widget | 无 |
| `ui.value_changed` / `ui.submitted` | 声明相应能力、且已支持载荷的 Widget | `value`：TextInput 为 string，Slider/InputNumber/ProgressBar 为 number，Checkbox/Switch 为 boolean |

没有该能力的控件不发布事件。未知事件及尚未支持的载荷明确拒绝。Widget 的只读
`ui.behavior_events` 发布事件名称、`requires_target`、参数名称/类型、
`required_schema=4`、`required_epoch=8` 和 `needs_migration`；根节点
`ui.behavior_owner_events` 发布生命周期目录。schema 3 查询也发布这些目录，使模型能在
升级前发现真实能力；执行行为编辑仍要求显式升级。schema 4 的 `behavior.owner` 另发布
只读 `ui.behavior_events` 生命周期目录。声明自定义事件通过共享的类型化事件 Reference
绑定，不开放任意宿主事件字符串。

资源绑定使用 Project 的 `ProjectDomainAssetReference`，资源 kind、存在性、权限与
可选精确 revision 由正式 Project 关系校验处理。删除仍被行为引用的 Widget 返回诊断，
需要先删除处理器或解除绑定。完整资源复制和包重映射使用整批
`ProjectDocumentIdentityMap`：同时重新派生 UI 与蓝图身份、映射本地目标及资源，
内部精确 revision 必须存在对应映射，不能改为最新版本；外部引用保留。
资源依赖发现返回全部行为资源绑定。

当前外观剪贴板 `LayoutFragment` 不包含行为闭包，因此复制/克隆任何被行为 Slot
引用的子树会明确拒绝；删除或替换该子树也不能产生悬空绑定。未关联行为的子树仍可
使用现有片段操作。需要保留行为时采用完整资源复制。跨文档子树的行为闭包移植是后续
能力，不通过丢弃逻辑实现表面成功。

M3 动态 Pin、Handle/Resource 与函数/任务定义正文要求 epoch 9。局部属性修改保留
完整定义；未使用这些特征的 schema 4 仍声明最低 8，旧普通 layout 构造器不隐式升级。

### 宿主事件能力投影

`behavior::event_capabilities(&LayoutDocument, Option<UiNodeId>)` 是公开纯查询，复用
`UiBehaviorHost` 对真实 WidgetDescriptor 和类型化 payload 的验证；返回支持事件、目标要求、
输入 schema 与显式迁移要求。Frontend/运行桥可查询同一能力，不能将发现结果作为项目授权或写入。
创建处理器仍由所属 UI Asset Adapter 执行正式行为 Command。

事件能力另含 `behavior.runtime_supported` 与 `behavior.runtime_note`。密码 TextInput 的
值改变/提交仍保留作者 String 输入端口与已有处理器身份，可正常存读；当前安全宿主未接通，
运行桥不向 VM 传递保护值，GUI 创建入口禁用并说明。普通文字/按钮事件继续可运行。

Author widget queries include readonly `ui.allowed_properties`, derived from the
same registered widget/style allowlists as validation. It publishes canonical
`attribute.<key>` fields, wire and literal types, ranges, units, examples and reset
requirements. Colors, font size, backgrounds, padding and spacing use these
individual fields through `ui.property_set` / atomic `ui.properties_set`.
`attribute.style` is reserved and returns Unsupported; placement/identity use
typed fields and `ui.layout_set`. `ui.stylesheet` is a readonly source projection,
not an advertised property-set stylesheet operation. Observation catalogs are
never stored as author properties.
