# blueprint_program_codec

Blueprint 正式发行数据 codec。将已编译程序与独立实例绑定计划转换为显式、有界的版本一 DTO，
加载后重建唯一 `blueprint::CompiledProgram`，运行路径不依赖作者编译器、Project、存储或 Widget。

## 入口与合同

- `encode_program` / `decode_program` 使用 `cell.blueprint_runtime_program`、schema 1、program ABI 1。
- `encode_source_metadata` / `decode_source_metadata` 使用 `cell.blueprint_runtime_source`、schema 1，
  只锚定单个精确 BlueprintLibrary 资源中的全部 Definition；该 marker 不可执行。
- `decode_prepared_program` 可直接保留核验后的共享运行索引，避免安装端重复准备。
- `decode_program_candidate` 先严格解析一次私有 DTO 并报告保守派生费用；宿主在全包准入后
  消费 opaque candidate 构造程序。candidate 不暴露或持久化作者图，不重新定义节点签名。
- `encode_binding_plan` / `decode_binding_plan` 使用 `cell.blueprint_runtime_binding_plan`、schema 1、ABI 1。
- `ProgramEncodeContext.library_catalog` 必须是发布构建冻结的精确可信目录，且包含程序调用和名义
  库类型所需来源。目录是只读合同；它不能授予执行权限，也不能代替运行设备或外部函数模块。
- 严格匹配 schema/ABI，未知字段、重复 JSON 字段、重复领域 ID、非法连线和不完整合同明确拒绝。

所有 `NodeKind` 都由穷尽转换覆盖。图只存节点语义、数据连接和执行连接；节点端口缓存由正式
`Node::new` 重新计算，函数调用通过表索引复用同一 Arc。复合默认值与库类型来源经既有校验构造器
重建；函数合同摘要复用 SDK 算法。库目录属于发布内容，实际实现、平台与能力授权仍由 Player 核验。

流程控制指令保留动态输出角色、顺序及匹配值。指向 Reset、Open、Break 等入口的执行连线同时保留目标引脚；
仅使用普通入口时，编码器省略空的入口映射。字符串分支必须显式记录是否区分大小写。计数器、门状态与正在执行的循环属于运行实例，不进入发行程序。

坐标、尺寸、注释、折叠、连线路径和节点显示标签不进入运行载荷。当前 SourceMap 中的运行身份、
公开端口映射及生成类别完整保留。进程内 Handle/BytesLease 不可冻结；Bytes 运行节点和 Host
能力继续存在。作者未保存来源 `ResourceVersion::Author` 不可写入发行数据。

类型/接口专用 BlueprintLibrary 不保存作者正文，source marker 列出同一 Published 资源的完整
DefinitionSourceKey 锚点；读取时与 Manifest ResourceRecord 的精确来源交叉核验。实际类型/接口
必须已进入使用方程序，不能将别的代码拥有者程序借作此 Library 的 descriptor。

实例计划与代码分开保存，包含固定资源、实例身份、绑定、初值和公开端点。codec 完成静态一致性
校验；真实对象存在性、Run/Owner 权限、导入解析和生命周期仍由现有 Runtime 安装路径验证。

## 预算与检查

默认最大输入为 32 MiB、100 万 JSON token/转换项、96 层 JSON 嵌套；调用方只能收紧这些硬上限。
原始字符串及数字 token 在 serde 分配前限制为 64 KiB；解码后字符串也限制为 64 KiB。
运行值最大 32 层，SubGraph 最大 16 层；JSON 总深度可能先达到全局限制。类型、图、函数及
PreparedProgram 索引继续接受运行内核的现有预算，不序列化内存指针、分配容量或预计算缓存。
发行转换沿顶层图与递归 SubGraph 共享内核 DefinitionLimits 的图/节点/端口累计预算，编码和解码
执行相同限制。每个内联图计入预算，共享同一内存图的多个 SubGraph 分别计数。节点构造逐个扣除，
防止紧凑高 arity JSON 先物化整批派生端口后才被内核拒绝。

解码执行原始字节预扫描、重复字段校验、私有 DTO candidate 的节点/隐式 arity 预检、DTO 转换、`CompiledProgram::validate`、图校验和
`PreparedProgram::prepare`。输入预扫描与物化是独立的有界阶段；静态校验成功不是执行授权。

## 验证

```bash
cargo test --locked -p blueprint_program_codec
cargo check --locked -p blueprint_program_codec --target wasm32-unknown-unknown
```

回归分别检查实际 VM 输出、精确来源与绑定、名义复合值、函数调用 Arc 注册、确定性、缺失/伪造
合同、重复字段/身份、未知字段和预算失败。发行容器及 Native/Web 实际运行须分别验证；见[发行文档](../release/README.md)。
