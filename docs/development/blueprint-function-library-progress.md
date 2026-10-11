# 蓝图函数库阶段进展

> 2026-10-11 开始实施；分支 `codex/blueprint-function-library`，起点 `5730aef2`。
> 用户已批准按阶段实现、测试、运行、同步文档并提交，全部完成后统一检查。

## M0 契约与接入准备

已完成静态契约阶段。当前增量包括纯标量 CallableSpec/LibrarySpec、精确实现引用、稳定端口与参数身份、
约束及预算验证、静态 JSON Schema、互操作样例与独立 ID 黄金向量。
这是新函数库描述格式，不改变现有 Blueprint/UI/Scene/Prefab 作者信封版本。

准备材料包括[源码接入清单](blueprint-function-library-source-map.md)、
[标量契约 v1](../architecture/blueprint-function-library-contract-v1.md)、
[契约结构 Schema](../architecture/schemas/blueprint-function-library-v1.schema.json)和
[后续里程碑](blueprint-function-library-milestones.md)。

当前环境已将本地缓存中的全部 LFS 资源实体化，字体文件大小及摘要通过检查；
锁定 Rust 工具链与 Native/wasm32 目标均可用。环境恢复没有改变资产内容或依赖版本。

验证结果：

| 验证 | 结果 |
| --- | --- |
| `cargo test --locked --offline -p blueprint_definition` | 35 个单元测试、4 个集成测试通过；doc-tests 通过 |
| `cargo check --locked --offline --target wasm32-unknown-unknown -p blueprint_definition` | 通过 |
| `function_library_contract` 实际运行 | 接受合法 fixture、输出稳定 PortId；拒绝缺失确定性的 compute Function |
| 严格解析运行复验 | 根/函数/字段/标量数组及 none 额外字段五种原先被接受的非法形状全部拒绝 |
| JSON Schema | Draft 2020-12 结构检查及共享 fixture 通过；语义仍由 Rust 校验 |
| 文档、依赖政策、`cargo fmt --all -- --check`、`git diff --check` | 通过 |
| 全库格式登记检查 | 未通过，见下方已核实的基线差异；本次新增格式无新增登记诊断 |
| GUI / 真实 guest 执行 | 不属于 M0 静态契约范围，未以编译检查代替验收 |

本机证据目录：`/Volumes/App/codex/cell/blueprint-function-library/m0/`。
主要记录为 `tests.log`、`contract-run.log`、`contract-invalid-run.log`、`strict-contract-run.json`、
`wasm-check.log`、`environment-after-lfs.json`、`format-check.log`。
审查修复了普通 Serde 派生接受数组，以及无参数 enum 变体忽略未知字段的问题；回归使用原始 JSON，
不先转换为会丢失重复键的 JSON Value。新契约生产依赖仍仅 cell_id 与 serde。

全库格式检查发现起点提交已有的登记差异：`app/cell_editor/src/automation/engine.rs` 的
`wire_value`/`run` 实际序列化位置与机器登记中的部分 `pump` 项不一致。
已用 `git show HEAD:<path>` 与原登记逐项复核，本阶段未修改该源码或重写这些既有登记。
新函数库格式仍纳入同一个机器登记，不豁免检查或降低全局规则。

## M1 内置 SDK 与调用机制

下一阶段接入标签宏、显式库注册与真正 Rust 函数调用。先验证 SDK 与 ProgramInvocation/Runtime
调用路径，M1A 再接作者节点、GUI 与持久化，避免在运行机制尚未验证时先改作品格式。
