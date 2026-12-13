# 样式作者费用形状

`eui::declarative` 导出的 `StyleParseShape`、`StyleSheetShape`、
`StyleResolveShape`、`StyleDeclarationShape`、`StyleMatchWork` 是进程内纯数字 DTO，
没有 Serde、Project、存储、历史或权限协议。它们提供费用证明的原始规模，不决定任何
上限、准入、结算或作者状态；调用方仍须在相应工作和分配发生前预付费用。

## 接口及所有权

```rust,ignore
StyleSheet::authoring_parse_shape(css: &str) -> Result<StyleParseShape, DeclarativeError>
sheet.authoring_shape() -> Result<StyleSheetShape, DeclarativeError>
sheet.authoring_resolve_shape(element: &UiElement) -> Result<StyleResolveShape, DeclarativeError>
```

三个接口的成功路径都不创建 String、Vec、Map 或 AST。错误继续使用普通 CSS String
诊断，调用方必须预付原有错误元数据分项，不能把“成功无分配”外推到报错路径。

- `authoring_parse_shape` 与正式解析共用 block、selector、declaration visitor。
  借用视图按正式非嵌套注释规则跳过注释，包含注释拼接后形成的标签、class、键和值。
  原始声明计数保留重复键造成的临时分配；逗号展开的每条规则分别计声明表。
- `authoring_shape` 借用实际解析后的规则，计实际保留的 selector 文本、class 项与声明。
  被重复声明覆盖的临时项已不在这份保留形状中，不能替代 parse 的累计分配计数。
- `authoring_resolve_shape` 复用正式 resolver 的同一借用匹配核心，返回 Work、匹配规则、
  每个匹配声明表的 clone 规模、行内声明规模，以及最终级联表的保守项数／文本上界。
  所有匹配规则都计入，即使它们的键随后被覆盖。未知 token 可能被后续声明覆盖，形状
  查询不会冒充 token 验证或额外拒绝这种合法输入。

正式匹配不再为每条规则收集 `Vec<&str>`。它以借用迭代器匹配每个必需 class，保留
重复 class、ASCII 空白、tag 大小写、id 精确匹配、特异度及同特异度源顺序语义。
重复扫描 class 文本计入 Work，不把其字符数乘以解析 AST 当作 Stage。

## Work 与分配分项

`StyleMatchWork` 包含规则访问数、借用字符串比较数及双方字节数上界、每次 class
扫描字节数、排序比较次数上界。匹配排序的保守比较次数使用 `matched_rules²`，只属于
Work。`matched_rule_pointer_bytes` 是最终规则引用数组的逻辑字节；调用方另外支付
Vec 增长与稳定排序 scratch，不得把逻辑长度当作累计分配。

这些是列出的原始 Work 分项，尚不包含 `UiElement` 属性 BTree 查找、声明表遍历／插入、
来源解析或形状查询自身的扫描。调用方须结合其属性数、声明规模与调用拓扑补齐，不能
将 `StyleMatchWork` 字段简单相加就当成整个 matcher／resolve／预检的总 Work。

`StyleDeclarationShape::clone_staged_bytes_upper` 仅闭合这些声明表 `.clone()`：原生
BTree 节点、每个 String 键和值的长度，以及每次分配的余量。它采用锁定 Rust 1.100.1 的
BTree B=6 模型：每节点十一对 KV、十二条子边、非根至少五对 KV，并额外保留头部、
对齐及分配余量。该模型按目标 `sizeof`/`alignof` 计算，不假定 64 位指针；升级工具链
或更换容器实现时需要重新审查。它不是 allocator usable size、峰值 RSS 或完整 resolve
费用，也没有新增任何预算池。

完整样式解析／resolve 的调用方还须组合：去注释缓冲、block 原始声明与重复覆盖、
规则 Vec 与 selector class Vec 的累计增长、merged cascade 插入、来源表、解析值表、
token 格式化和错误路径。DTO 保留相应项数、字节数和 token 数，避免把扫描与这些分配
混成同一个数字；`cascade_upper` 的 BTree 数是最终单表规模，不是插入过程累计费用。

## Builder 费用明确另付

这些接口不覆盖 Widget 构建。完整作者验证还须支付以下现有所有权路径：

- Builder 的属性覆盖、`binding_sources.clone()`、Slot 来源、属性表与浅元素副本；
- `resolve_layout_attributes` 在解析属性改变时的 children/text 副本；
- `build_element` 在作者 token 解析值变化时 `Cow::to_mut()` 创建的元素／子树副本；
- 原生 Widget／索引／源身份、注册合同、工厂、style adapter、闭包 payload；
- 真实调用拓扑导致的多次 resolve，以及同一领域准备／transition 中的重复完整验证。

调用方可按真实拓扑与子树字节保守支付，或先优化实际复制路径后另证等价；不得仅使用
本接口的声明表计量，就称完整 UI 构建已获得较小费用上界。

## 验证

单元 oracle 保留改动前的 parser、class Vec matcher 和 cascade，比较接受／拒绝、
具体 CSS 错误、解析字段、特异度与最终 `ResolvedStyle`；覆盖注释拼接、Unicode 空白、
重复声明／class、tag/id/class 组合与行内覆盖。独立集成测试使用线程局部分配计数器，
验证三个成功接口零分配，并以真实声明表 clone 分配核对原生 primitive 上界。

```bash
cargo test --locked -p eui --lib declarative::style_sheet
cargo test --locked -p eui --test style_authoring_shape
cargo check --locked -p eui --target wasm32-unknown-unknown
```

这些是共享逻辑的 Native 测试／Web 编译门，不代表编辑器 Command、保存冷恢复、
Native/Web 运行、交互或视觉验收。UI 接线后须继续验证其自己的完整费用组合和正式工作流。
