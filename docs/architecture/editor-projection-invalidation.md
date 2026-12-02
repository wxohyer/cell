# Editor 属性投影的精确失效

## 编辑器当前入口

四个 Inspector 共用 EUI 属性页与动态挂载容器。工作台选择活动属性页，各领域前端负责解释字段、权限、分组和草稿。新增属性时从对应领域入口开始。[工作台路由](../../app/cell_editor/src/ui/inspector_host.rs)

| 属性页 | 领域入口 | 行级更新的粒度 |
| --- | --- | --- |
| 蓝图节点 | [BlueprintNodeInspector](../../frontend/blueprint/src/inspector.rs) | 节点字段和高级坐标各有独立身份。结构变化核对字段清单，值变化仅投影订阅它的可见行。 |
| UI 控件 | [UiWidgetInspector](../../frontend/ui/src/inspector.rs) | 行键包含选中目标集合、字段和编辑器种类。坐标收起时移除坐标行，名称、事件和样式按各自的来源更新。 |
| 材质 | [MaterialDefinitionInspector](../../frontend/asset_preview/src/material_definition_inspector.rs) | 按用途分组。折叠组卸载属性行，已编辑的候选仍由材质草稿持有。「应用材质」提交一次完整定义。 |
| Scene / Prefab | [SceneUi](../../frontend/scene/src/scene_ui.rs) 与[变换行](../../frontend/scene/src/inspector_transform_rows.rs) | 变换按位置、旋转、缩放挂载三行，每行的 X、Y、Z 单独比较。其它组件由各自的分组和字段编辑器处理。 |

四类属性页沿用 UI Inspector 的排版。共享样式管理标题、分组箭头、悬停底色、标签与编辑器尺寸。双列行共用 12 像素左右内边距、74 像素标签列和 6 像素列间距。Scene 的三轴仍可在同一行独立编辑，材质保留原生 RGB 色板。新增动态模板也要载入同一份样式。[共享样式与行工厂](../../eui_components/src/inspector.rs)

### 结构、展示值与提交

1. 选区、字段类型或分组展开状态变化时，领域先决定要挂载的行。共享面板在修改控件树之前完成新行构建与身份校验。保留下来的行沿用原控件、焦点与编辑状态。[InspectorPanel](../../eui_components/src/inspector.rs)
2. 挂载成功后，领域用 `set_rows` 安装相应的依赖。普通字段变化使用 `InspectorChange::Fields`，同一批变化命中的每行只读取一次。控制器比较展示值后才通知领域写控件，因此应分别观察字段读取和实际写入。[InspectorController](../../frontend/shared/src/inspector.rs)
3. 控件输入产生领域意图。前端持有未确认草稿，宿主通过原 Project Command 提交并按来源消费回执。投影缓存只保存界面比较所需的值。[输入与作品权威契约](editor-interaction-command-contract.md)

## 2026-10-26 审计基线

本节记录重构前的路径。以下只读审计以 `6febdfe4` 的十五份未修改运行源码为基线，没有执行 GUI 或声称视觉测量。
[UiInspectorRows](https://github.com/wxohyer/cell/blob/b1dbf9daf83c2c3526e00915d18121408f352bf7/frontend/ui/src/inspector_rows.rs) 已有稳定 FieldRowKey 和 retained
行；相同 order 的 KeyedFieldRows reconcile 会直接返回，普通值修改通常不重新 mount。
TextInput 同值 set_text 也已有短路，focused Draft 和部分 pending／rejected 反馈已有保护。
这些既有保护必须保留，不能仅删 revision 比较来制造缓存命中。

重复成本发生得更早：App 的 Inspector sync 调用
[UiAuthorViews::inspector_snapshot](../../frontend/ui/src/author_view.rs) 生成整组字段；
之后才比较包含 root／revision／全部 fields／focus／ProjectRevision／theme 等的整面板
presentation。任一变化，或有 pending／颜色／公式候选，就进入全行同步分支。
当时稳定控件复用仍不能阻止整字段投影和许多无关行的可变访问。

UiScene 的可变访问本身会标 dirty／索引失效，即使具体 setter 最后发现值相同仍可能
唤醒 Scene；应在进入可变访问前确定 dirty rows。新设计同时减少字段查询、行访问和
控件变更，不把“没有重新 mount”或 setter 内部相等短路当作全部优化。

## 修改值与确认值

修改一个 UI 控件属性，不得仅因 document revision、ProjectRevision、保存／WAL 状态或
当前焦点变化，重新查询、reconcile 或可变访问整个 Inspector。Project／Document 仍是
唯一作品事实来源；输入控件的 Draft 只是局部候选，不能以“屏幕已有值”替代正式接受。

一行若已经显示最终被接受的语义值，成功回执只完成该行的 pending／错误／版本确认，
不再次 set_text／set_value，不打断光标、选区、IME、焦点、下拉／颜色候选或滚动位置。
保存格式、结果索引和 WAL 不保存 WidgetId 或这些视图状态。

若实际接受值经过规范化、校正或产生联动，按权威实际 Diff 回填发生变化的行和明确的
依赖行。比较不只看显示字符串，还包括类型、默认／主题／覆盖来源、mixed、可编辑性等
影响该行展示的事实；数值显示格式与作者语义分开。不能把空 Diff 当 no-op 证明。

## 行身份与三类 patch

行键由完整 Project／Asset／SemanticRef、property key、字段 schema／control variant 和
必要 selection scope 组成。它与滚动下标、每次变化的 document revision 分开。多选使用
确切目标集合，并保留主选择和作用域变化的语义。

- Value patch：利用完整 actual Diff 与依赖索引定位受影响行。只读这些行所需的当前
  typed component／字段投影；不能先生成整面板 snapshot，再以逐行相等比较冒充局部查询。
- Structure patch：仅在选择、控件类型、字段能力、条件组或真正 schema 结构变化时，
  reconcile 相关区域。复用未变 RowKey 的 Widget 和 Draft，不重建整面板。
- Context patch：更新授权、可用性、提交基线、保存状态等共享 metadata；它不能自动
  变成所有行的 value patch。新交互读取当前基线，已开始 Draft 保持原冻结基线。

依赖包括联动属性、继承／stylesheet／主题／token、multi-select mixed、来源徽标和
条件显隐。一个属性影响多行时必须完整更新这些行，不能为了“只一行”遗漏真实变化。
主题或权限确实影响许多行时允许对应范围失效，但不据此重新读取无关字段。

## 结果、并发与恢复

Gui、CLI、Agent、Undo／Redo 和外部已接受修改共用同一完整 Diff 消费路径。小回执只
改变交付方式，不截断权威 Diff；大 Diff 可按原绑定分页完成，但不能先以 docChanged
广播强制整面板物化。

- 本地确认：基于 CID、完整 owner、view generation 和 row draft generation 关联回执。
  最终值相同时只 ACK；新 Draft 已出现时，旧回执不能覆盖其文本。
- 规范化／Undo／Redo／外部值：更新权威行投影。若同一行有并发 Draft，保留候选并标出
  冲突／重新确认要求，不把旧候选当最新作品，也不吞掉已成功的 Project 修改。
- 拒绝：只更新原目标行的错误与必要恢复值；不生成补偿 Command 或重置其它行。
- Unknown：保持原 CID 与 pending 状态，查询确切结果，不盲重发。迟到成功仍消费到原
  项目历史；只有匹配当前视图作用域的 patch 可以影响当前控件。
- 取消、焦点和 IME：局部 Draft 清理不得修改历史。焦点改变只处理相关两行／候选，不
  因全局 focused-widget 键变化刷新所有行。
- 缺失事件或来源不连续：显式进入投影恢复。重新获取受影响 scope 的完整权威数据并
  标记原因；不能把不明变更默认当普通单字段更新，也不能默默丢失变化。

背景 Save／flush 不是整面板重建理由。真正的短期 author seal／权限变化可更新受影响
交互状态；不会把全局版本号作为每行显示值的失效键。

## 验收门

实现后分别记录上游字段查询、可变 Widget 访问、实际 value setter、row mount／unmount、
layout 失效与绘制失效；稳定 WidgetId 不能证明没有全行查询，可视绘制一帧也不能单独
证明整面板重建。计数只覆盖 Inspector 因果范围，不用暂停中的 Preview 成本混报。

| 场景 | 退出要求 |
| --- | --- |
| 连续 idle／光标闪烁 | 无作者字段重查、全行 reconcile 或无效可变访问 |
| 多次 Draft／取消 | 只有本行候选变化；Project revision／history 不变，无整文档读 |
| 单字段确认且值一致 | 一次 Command／history；本行 ACK，输入 value setter 为零；其它行不查询、不 setter、不 remount |
| 规范化及联动 | 只更新实际变化及依赖行，完整实际 Diff 与 UI 值一致 |
| Undo／Redo／CLI 修改 | 相同字段集精准失效，稳定其它行身份、滚动、焦点和未提交候选 |
| Save／flush／no-op | 不借版本或 busy 状态重建整面板；必要 metadata 单独更新 |
| 迟到／乱序／Unknown／拒绝 | 原成功被消费，不覆盖新行 Draft／其它文档，不盲重试 |
| 单行 schema／选中对象改变 | 只重建相应区域，移除行按 Input 契约取消候选，其它稳定行复用 |
| 保存重开及 Native／Web | 权威值与完整作品一致，双端真实交互验证；视图缓存不进入作品格式 |

这些是验证条件。各前端的实测范围分别见[蓝图](../../frontend/blueprint/README.md)、[UI](../../frontend/ui/README.md)、[材质](../../frontend/asset_preview/docs/material-definition-inspector.md)和[Scene](../../frontend/scene/docs/inspector.md)。
