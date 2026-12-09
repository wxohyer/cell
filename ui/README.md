# cell_ui

`cell_ui` 拥有平台无关的 UI 持久身份、节点/有序父边、布局 Slot 值、资源组合值和运行树数据。
不依赖 Project、编辑器、EUI、Widget、渲染或窗口；当前依赖只有 `cell_id`、
`blueprint_definition`、serde 与 serde_json。运行树使用独立 `cell.ui_runtime` 1.0 基线发布 codec（wire schema_version 为 1），不携带作者 Blueprint 附件。

`plot`持有版本化曲线绑定与只读函数签名目录；目标、函数端口、系数变量均用稳定身份。
作者命令、可信注册表及名义标记协议见[Plot绑定](docs/plot-bindings.md)，数值执行仍由Runtime/Player负责。

资源引用是类型参数：作者适配使用 `ProjectDomainAssetReference`，发布/运行适配可使用
经过验证的只读发行引用。实例 ID、精确引用及构造 ABI 都保持完整，不通过名称猜测身份。
节点、Slot 与组合模型只有一份实现，`ui_editor` 使用类型别名及重导出。

`runtime::validate_structure` 是作者与运行适配共用的有界树校验：检查根、节点身份、
唯一名称、有序单父边、可达性、循环、深度和文本/属性数量预算。它不检查控件类型、CSS、
Slot 数值及控件子项规则；这些继续通过 EUI 正式注册表和布局校验完成，避免复制控件语义。
调用者须同时验证来源资源、公开 Slot、绑定、实际编码字节预算及 EUI 语义后才能运行。

`ui_editor::LayoutDocument` 是作者侧组合外壳，持有行为附件、作者 codec 和 Project
命令；现有严格格式、字段顺序、两空格编码与稳定 ID 保持。EUI 构建/变更方法、Slot 数值转换
与 CSS lowering 已统一由 `cell_ui_eui` 提供；作者适配与共享 Player 运行物化使用同一转换。
本模块不提供另一条作者写入、保存、历史或 ProjectSession 路径。

验证入口：

```bash
cargo test --locked -p cell_ui
cargo test --locked -p ui_editor
cargo check --locked -p cell_ui --target wasm32-unknown-unknown
```

设计及迁移范围见[运行器设计](../docs/architecture/cell-player-and-release-design.md)与
[分阶段计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-refactor-plan.md)。

## 发布 UI codec

`runtime_codec::encode_runtime/decode_runtime` 使用严格必填 `schema_id = "cell.ui_runtime"`、
`schema_version = 1`、root、nodes、stylesheet 和 public_slots。未知字段、各级重复键、
作者 attachment、非空构造 Property 作者缓存、非有限数值和超预算正文明确拒绝。
发行树中资源实例的 `properties` 只允许为空；每个挂载的构造运行值由外层包关联的
预编译实例绑定计划唯一提供，运行器不再解释 `AuthorValue` 或编译构造表达式。

编码使用有最大分配容量的 Writer；解码先检查输入字节，再以 streaming preflight 检查
总字符串、结构/集合和重复键预算，之后才分配 typed UI 树和反序列化资源引用。
作者转换前的内存树仍通过共同规则检查构造 literal，限 4096 项 / depth 32；
发布器核验来源与构造 ABI、编译实例计划后清空缓存，再编码发行树。
Slot 仅在本层检查 wire 的有限数；
具体数值范围、CSS 和控件合同仍由 `cell_ui_eui` 调用 EUI 正式实现。

`validate_runtime_references` 遍历每个资源实例，Host 回调验证它属于包内完整精确闭包，
返回资产身份以核对构造 Property endpoint。此检查可在发布器清空构造缓存之前调用，
与发行 wire 拒绝非空缓存的规则分别承担来源核验和数据剔除职责。
它不读取作者项目、不递归抓取资源、不截断引用，
也不把完整性检查解释为执行授权。每个 UI 的已编译行为及物理绑定由外层发布索引另行关联。
