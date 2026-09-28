# 内嵌蓝图实施记录

用户于 2026-09-29 批准[实施计划](embedded-blueprint-implementation-plan-2026-09-29.md)，要求每个 M 阶段一个中文提交。实施基线 `interractive / 210a2386`，规划基线为 `e36049ad`。基线切换只新增此前规划文档，生产代码相同。

## 阶段状态

| 阶段 | 状态 | 提交 |
| --- | --- | --- |
| M0 公开接口与合同 | 已完成 | `ea69c1c0` |
| M1 纯定义与地址 | 已完成 | `8dd812f6` |
| M2 资源内嵌与持久操作 | 代码与自动门禁完成；原生操控待解锁 | 本阶段提交 |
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

## M1 实现与证据

- 新增纯 `blueprint_definition`，仅依赖 cell_id/serde；抽取原 17 类模板、属性、Node/Pin/Connection，保留原 ID 与旧 schema 2 编码。纯 Definition、GraphData 与泛型 BehaviorSlot 校验身份、连接和预算，未完成图可保存。
- 图级语义请求、AuthorPlan、EditSession、回执重放与编译门面接受显式 GraphTarget；旧 graph/main 与 Definition/Graph 路径严格区分，完整身份校验不猜测路径后缀。
- 前端快照、Inspector、Palette、连线、层级和 TitleBar 视图租约包含完整所属图；导航缓存按图隔离且限制 128 项。切图取消旧 Draft/视图输入，已接受作者写入仍消费，迟到结果不覆盖新图。
- 测试：纯定义/Blueprint Editor 共 58 passed；Blueprint 前端 154 passed/1 既有 GPU ignored；共享前端 19 passed；App 蓝图定向 41 passed/7 既有 ignored。补充 App 回归证明 A 写入后切 B 不丢确认结果、切回 A 可读持久值；双图 scoped Session 不互相命中。
- 编译：纯定义、Blueprint Editor/前端与 Cell Editor 的 wasm 库检查通过；Cell Editor Native tests 编译通过。日志 `/tmp/embedded-m1-*.log`。
- 文档、受影响文件 rustfmt、diff --check 和依赖政策检查通过。M1 未进行新的 Native/Web 视觉验收；这是作者身份与定义抽取阶段，UI/Scene 内嵌持久化及运行闭环在后续阶段完成。

## M2 实现与证据

- Blueprint schema 3、UI schema 4、Scene/Prefab schema 6 已接入；旧构造器/旧正文普通保存保留格式，新正式适配器显式启用。Project epoch 8 与 Intent 6 防止旧 writer/恢复器重写新文档。
- 纯 EmbeddedBehavior、变量/事件/接口/端口/Binding/Handler 身份及 Slot 已实现。普通创建不复用删除过的 ID；确定性映射用于初始化、迁移和复制双镜像。None 只适用于 Object/Any，未知字段和新增 Slot map 的重复 JSON 键拒绝。
- 同一个 owning asset 的行为 ensure、处理器、图/节点/连接、变量、初值、接口和绑定使用共享 helper、宿主校验及完整正逆 Diff；GUI Controller 与公开 Command 走同一资源 Adapter，不建隐藏资产或独立历史。
- 字体、布局/Slot/批量属性、Transform、材质/特效等原有编辑保留完整行为。含关联目标的子树/片段复制明确拒绝尚未支持的逻辑闭包；整资源复制与包导入重映射内部身份、资源与精确版本。
- 新 ProjectDocumentIdentityMap 为 saved/dirty/历史镜像提供全批次精确版本映射；有限循环与多历史普通复制已验证。现有包仍每资产一份正文，非当前历史 pin 明确拒绝，没有退回 latest。
- 正式 opaque 迁移 Port 与 CLI/MCP `domain.migration.prepare/apply` 支持完整审阅、授权复核、预算和一次消费。SameSession、Head、作者状态、注册配置与权限变化使旧计划失效；Applied 后通知故障保留原成功回执。
- Cell Editor 新建空项目初始化到 8；已有项目菜单明确“备份并归档旧历史”。缓存 Session 的领域注册配置可由可信组合根更新，不推进作者历史。CreateAsset 的初始正文在发布前验证格式屏障，memory-first 确认采用同一门禁。
- Controller 完整读取所属资源图，采用确切 Definition/Graph；真实双图切换仍消费 A 的迟到成功，不能安装到 B。完整 graph record 用于内部 Diff，公开查询裁剪大记录且声明被省略值，短身份/类型/端口可查询。属性/移动局部重放严格匹配完整确认结果，未用弱比较换取性能。
- 测试：纯定义/Blueprint Editor 73 passed；UI Editor 全包 99 passed，资源 strict 定向 1 passed；cell_3d/Scene Editor 315 passed/1 既有 ignored。Project 定向 182 passed、精确复制 memory-first 5 passed；Root 最终 Project lib 156 passed 与 Native 迁移端口 3 passed。
- App Controller 最终 133 passed/6 既有 ignored，memory-first 作者整合 14 passed。新增 UI/Scene 所属图创建、共享 Undo/Redo、保存关闭重开与字节一致性均通过；新格式属性回显、真实双图和旧版本门禁覆盖。自动化迁移/宿主创作 2 passed、schema 6 passed。
- 编译：纯/编辑器、UI/Scene、Project 与 App wasm 库检查通过；原生 QA Bundle 和独立 Bridge 已构建。完整日志 `/tmp/embedded-m2-*.log`、`/tmp/ui-embedded-*.log`。Scene 全包 doc 初次遇 E0463 artifact 错误，单独重跑 doc 通过；初次命令没有标为整体成功。

原生操控当前受环境限制：更新 QA Bundle 后，CUA 启动报告 Mac 已锁屏且不能自动解锁；已请求用户手动解锁。实际菜单点击、运行中的独立 MCP 创作与 App 关闭重开尚未完成，不能将 Native Session 测试或原生构建替代这些证据。解锁后继续该验收；浏览器实际运行仍未验收。M2 没有宣称行为已运行，执行内核及宿主仍按 M3–M5 推进。
