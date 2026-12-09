# Cell Release

`cell_release` 拥有 `.cellapp` 运行容器的 v1 codec、索引、逻辑内容身份和有界字节读取。
领域正文保持不透明，由 Blueprint/UI/Scene 等所属模块解码和验证。本模块不依赖 Player、
Project、编辑器、领域编译器或 GPU，也不提供运行授权。

[Publish](../publish/README.md) 构建发行内容，独立 [Cell 加载器](../app/cell/src/package.rs) 读取并
校验实际 profile。发行容器不是 `.cell` 工程或 `.cellpack` 资源交换。见
[运行器设计](../docs/architecture/cell-player-and-release-design.md)。

## 容器合同

整数使用 little-endian。包内偏移相对包起点，外壳提供已验证的包起点和长度。

| 偏移 | 字节数 | 字段 |
| --- | --- | --- |
| 0 | 8 | magic：`CELLAPP` 后接一个零字节 |
| 8 | 4 | container_version：1 |
| 12 | 4 | header_length：80 |
| 16 | 8 | package_length |
| 24 | 8 | manifest_offset：固定 80 |
| 32 | 8 | manifest_length |
| 40 | 32 | manifest_sha256：实际完整清单字节的原始 SHA-256 |
| 72 | 8 | reserved：必须全零 |

Manifest 紧接 Header，是 `schema_id = cell.runtime_package`、`schema_version = 1` 的
严格 JSON。未知成员、重复成员、未知 enum、未知版本均拒绝。资源来源使用现有
`db::ProjectId/AssetId/AssetRevisionId`；所有摘要复用 `db::BlobId`，JSON 为
`blob:` 加 64 位十六进制。容器身份与领域 codec 身份分别验证。

每块 `none` 或独立 raw `deflate`，起点 8 字节对齐，禁止范围重叠。已存与解码字节分别校验摘要，
解压必须读到 StreamEnd、精确消费输入且输出长度与声明一致；截断或尾随压缩数据均拒绝。
无引用物理块、缺失来源/启动/依赖/变体引用、重复身份、错误角色和整数溢出均拒绝。

## 数据及内容身份

`Manifest` 保存应用入口/窗口默认、运行 ABI/codec/Host/函数合同、能力与目标 profile、
精确来源资源目录、依赖/变体、显式动态集合、启动集合、物理块、符号与许可引用。
`ResourceRecord.runtime_descriptor_chunk` 是所属领域运行描述块；领域描述承担稳定对象、
行为实例和精确程序来源的关系校验。本容器不将来源标识当作需打开的作者 Project。

`compute_content_id` 只投影白名单：schema、application、runtime_contract、target_profiles、
资源来源/类型/codec/依赖/变体/领域描述、动态与启动集合，以及许可内容。所有物理 chunk 引用
先解析为 `(role, decoded_length, decoded_sha256)`。集合按稳定语义键排序；变体中的载荷序列
保留业务顺序。投影使用工作区锁定的 JCS 编码后计算 SHA-256。

offset、物理 chunk id、已存长度/摘要、压缩方式、符号全部不参与逻辑身份。因此重压缩、
块重排、重编号、符号增删与换壳不改变 `content_id`；来源版本、入口、载荷、平台变体和许可
变化会改变它。Reader 先校验物理清单摘要，再独立重算逻辑身份；重算物理摘要不能掩盖伪造
content_id。该身份证明内容一致性，既不证明发行者签名，也不授予代码/函数执行权限。

`require_profile` 检查公共与 profile 能力；`render.pathtrace` 是 Reserved/Unsupported，
即使宿主误报支持也明确拒绝。本包没有光追或 OIDN 依赖。variant 的设备适用性与领域 ABI
由运行加载层按运行合同核对，容器校验成功不代表域支持已通过。

## 读取、预算与生产写入

`RangeSource` 是同步窄接口，现有 `StorageSource` 与 `SliceSource` 共用范围校验。
远端适配器必须固定会话内的 ETag/内容版本，并且只返回精确范围。异步 Web 适配可先读取
固定 Header，再按其有界范围读取清单，调用公共 `ReleaseIndex::decode`；本包当前不实现
HTTP、File 或 JS 调度，也不承诺 Web 产品入口已经接入。

默认支持上限：包 2 GiB、清单 8 MiB、资源 4096、块 65536、单块解码 16 MiB、同时载荷
64 MiB、JSON 深度 32、原始单字符串 64 KiB、JSON token/item 计数 100 万。宿主只能收紧。
清单原始扫描在构造 JSON 对象前限制深度/字符串/token，typed 结构构造前限制资源/块集合。
raw 字符串预算包含转义，故会保守拒绝超长转义表达。领域 DTO 仍须遵守自己的对象预算。

`ReleaseReader::open` 只验证索引；`read_chunk` 首次返回载荷前校验已存与解码摘要。
`DecodedChunk` 持有预算租约，调用方保留载荷时不能提前退还预算；deflate 同时计算已存和
解码暂存。每个 reader 拥有一个载荷池，跨 reader 的总宿主预算由上层统一编排。调用方复制
载荷、领域 DTO 分配、GPU 准备及持久源内存不属于该载荷池，必须由各自所有者计费。
取消/失败会释放尚未交付的租约，保留的已交付数据直到实际释放才退还。

`encode_package` 是内存制作侧 serializer：接收已完成领域验证的运行清单与载荷，计算
逻辑身份、压缩、求解索引偏移，随后用正式 reader 完整重读每块。它限制输出总长但不是流式
发布器；制作侧需要同时容纳输入、压缩暂存及结果，不能把 reader 的 64 MiB 当发布器总内存。
作者基线冻结和领域编译由 `cell_publish` 负责；目的文件暂存/原子替换与取消后删除暂存
由应用交付层负责，容器 codec 不拥有文件对话框或 ProjectSession。

## 验证

回归位于 [tests/container.rs](tests/container.rs)，覆盖独立 SHA-256 黄金向量、压缩/符号/
物理重编号/非零包起点不变性、来源/变体/许可敏感性、伪造逻辑身份、截断/未知版本/保留位、
重复 JSON/未知字段、引用/重叠/角色、载荷损坏、解压炸弹、预算租约、取消及错误范围适配。
容器、领域 codec、制作服务与独立 Cell 各有门禁；产品验证见
[分阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-refactor-plan.md)，不能由容器测试代替。

```bash
cargo test --locked -p cell_release
cargo check --locked -p cell_release --target wasm32-unknown-unknown
```

组合合同提供两个中立引用，不使容器依赖 Blueprint 或 UI：`ResourceRecord.behavior`
关联程序和实例 binding-plan 块；`constructor_bindings` 关联父资源内的原始实例 CellId、
确切目标 ResourceKey 与已编译构造 binding-plan。逻辑投影覆盖它们解析后的载荷内容元组。
所属领域加载器继续交叉核对实际资源/Definition/Slot/目标身份，容器摘要不代替这些校验。
新黄金向量为手工逻辑投影夹具 `tests/fixtures/minimal-logical-projection.json` 的 SHA-256；
容器回归同时覆盖行为块与构造块关系的身份敏感性，物理块复用不能合并来源或实例身份。

短于固定 Header 的文件现在归类为 `InvalidStructure("truncated package header")`；
超过文件支持上限才是 `BudgetExceeded`。容器负向回归验证这两类错误，避免将损坏的
短文件误报成用户可调整的容量问题。
