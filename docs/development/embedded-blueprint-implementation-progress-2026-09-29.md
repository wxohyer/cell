# 内嵌蓝图实施记录

用户于 2026-09-29 批准[实施计划](embedded-blueprint-implementation-plan-2026-09-29.md)，要求每个 M 阶段一个中文提交。实施基线 `interractive / 210a2386`，规划基线为 `e36049ad`。基线切换只新增此前规划文档，生产代码相同。

## 阶段状态

| 阶段 | 状态 | 提交 |
| --- | --- | --- |
| M0 公开接口与合同 | 已完成 | 本阶段提交 |
| M1 纯定义与地址 | 未开始 | — |
| M2 资源内嵌与持久操作 | 未开始 | — |
| M3 运行内核与会话 | 未开始 | — |
| M4 UI 交互 | 未开始 | — |
| M5 Scene/Prefab 行为 | 未开始 | — |
| M6 三入口与组合 | 未开始 | — |
| M7 复用与调试 | 未开始 | — |

## M0 合同冻结

- Blueprint 作者定义使用 schema 3，UI 行为格式 schema 4；Scene 与 Prefab 行为扩展使用 schema 6。Prefab 当前外层升级跟随内部 Scene 版本，不引入第二份行为 Owner。
- 新 ID 由纯定义领域拥有：Definition/Graph/Variable/Event/Export/Binding；原 `bpnode`、`bppin` UUID 和文本前缀保留。完整作者地址的项目和资源身份由 Project 请求上下文承载。
- 纯定义的资源/局部目标绑定使用泛型容器，实例化时沿用宿主的 canonical AssetId/AssetRevisionId、UiNodeId 或 Scene 局部目标。运行句柄不进入作者 Literal。
- 精确资源版本复制使用全批次 identity map；未提供完整版本映射时拒绝对应 pin 重写，不以 latest 补缺。
- RunLimits 初始约定：调用 100,000 步、深度 64、累计分配 16 MiB、单值 1 MiB；每帧 20,000 步；最多 1,024 行为实例、4,096 任务、4,096 排队事件、4,096 一次性 waiter、32 MiB 实例变量。具体实现可在不放宽持久/安全边界的前提下根据运行证据收紧。
- 时间片 Yielded 保留同步段所有权；WaitEvent 广播仅接受注册后事件；副作用结果按调用帧和执行序号保存；运行状态不会产生作者历史。

## M0 已发现并处理的基线问题

`font_edit_cache::tests::sparse_font_edit_matches_full_adapter_and_rejects_bad_inputs` 把字号 0 放进成功序列，完整 Label 构建明确要求正字号。原始复现见 `/tmp/embedded-font-baseline.log`。修复测试保留 4 次合法稀疏编辑，并明确检查两个路径拒绝非法字号、失败不污染缓存。

环境检查：`python3 scripts/check_environment.py` 已执行，Rust 1.90.0、原 Cargo.lock，LFS_failures 为空。构建与测试结果在各阶段真实完成后补充。

## M0 实现与证据

- `ProjectEntrypointPolicy`、当前单角色查询、Desktop/Web 端口及候选类型门禁接通；注册相同声明幂等，变更失效旧计划，清空和历史恢复均验证政策。入口跨目标错误脱敏，Remote Unsupported。
- Native 与声明式文件菜单增加选中资源设为 main/清空入口，使用确切版本的正式 Command。Host 委派保留前后资产授权。
- CLI/MCP 公开 `operation.ack` 与 `project.entrypoint`，活跃回执与去重 tombstone 分离；Pending、不确定 Failed 与 Completed diagnostics 不可释放或过期。公开完整 wire schemas、Slot 两种编码与 ID 前缀。
- 编译：最终 Native QA 包、Bridge 可执行程序构建通过；Cell Editor、Project 的 wasm 库检查通过，新增 Web 入口测试可编译。
- 测试：Project 默认全包 258 passed/1 个既有 ignored，memory-first 272 passed/1 个既有 ignored；UI Editor 全包 86 passed；自动化相关 45 passed（含 500 轮 query/prepare/apply、1500 次 ack）；Recovery diagnostics、入口桥、最新 schema 定向补充通过；GUI 主入口共享历史 2 项通过。
- 原生运行：独立 `/tmp/cell-embedded-m0-qa.cell`，菜单选中 UI 并设置 main；新独立 MCP 客户端读取菜单结果，再 prepare/apply 改为 Blueprint、Undo 后恢复 UI。工具发现 19 项并读取正式嵌套 schema；没有读取源码来构造这些作者请求。
- 生成物：`exports/embedded-blueprint/m0/native-mcp-acceptance.json`；完整测试日志 `/tmp/embedded-m0-*.log`。QA 最终实例 `93a64cbe-907b-490c-84bb-77672b486367`，验证后的 ProjectRevision 7。
- 文档、受影响文件 rustfmt、diff --check、依赖政策检查通过。

M0 没有宣称浏览器运行通过。扩大 wasm all-targets 时，已有 Native-only 测试缺少隔离/pollster/Desktop 类型；新增 Web 用例单独编译通过。旧项目仅只读打开且未通过可写 Host 补齐 project.view 时，入口查询明确 PermissionDenied，不在读取中赋权。
