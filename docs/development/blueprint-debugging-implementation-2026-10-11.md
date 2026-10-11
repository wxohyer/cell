# 蓝图断点调试与 VM 改进实施记录

用户于 2026-10-11 批准整体方案，按阶段实施、验证并提交。起始基线为
`blueprint-improve@5730aef2`。每个阶段独立提交，不混合尚未验收的后续阶段。

## 阶段

| 阶段 | 内容 | 当前状态 |
| --- | --- | --- |
| P1 | 作者调试位置、版本身份、节点访问与单步、策略原子校验及预算 | 已完成本阶段相关门禁 |
| P2 | 离线断点配置、用户状态持久化、范围与运行绑定 | 后续阶段 |
| P3 | F9、节点菜单、标记、命中高亮、列表与折叠图导航 | 待实施 |
| P4 | 结构化调用栈、变量、Pin 监视、轨迹与故障现场 | 待实施 |
| P5 | 跨实例同步调用恢复、异步来源与 Host 边界 | 待实施 |
| P6 | 执行模块收敛、热点索引化与完整应用验证 | 待实施 |

条件断点、日志断点和命中次数作为后续增强。

## 当前已批准的边界

- 断点属于用户调试配置，不写入 `.bp`，不改变作品 dirty、Revision 或 Undo。
- 作者声明与运行绑定分离；代码资源与宿主实例来源分离；绑定使用稳定节点身份和确切冻结版本。
- 默认 Run 级暂停，编辑器保持响应；只有选定 VM 能在单步许可内推进。
- 纯节点只在实际需求求值时命中；读取值不执行节点、Host 或改变缓存语义。
- 折叠输入／输出、注释和路由没有运行节点，不创建虚假断点或调用帧。
- 表现修改不应导致断点丢失、作品全文回读回写或重编译。
- GUI 和 Agent 复用同一正式服务；迟到控制校验项目、来源、运行和暂停租约。
- 测试项目和夹具按当前格式新建，不提供旧数据兼容或迁移，不删除或改写既有用户项目。

## P1 实现

- `DebugSite` 目录保留作者 SourceLocation、运行节点和可选精确 DefinitionSourceKey，
  拒绝不可执行位置、重复位置与不匹配的明确来源版本。
- `ParameterBinding` 保留入口参数值来源，不生成额外可见断点位置。
- Node 单步粒度与原 Checkpoint 低层效果诊断模式明确分离，尚未实现画布断点入口。
- 按 Frame、作者节点和访问 ordinal 去重断点；依赖计算不重复命中同次访问。
- 单实例策略预检全部 VM、版本、generation 和内存预算，再统一安装。
- 索引按高水位计费，访问记录计费并随帧回收；等待和子调用不重置执行预算。
- 覆盖依赖节点、循环、函数步入／步过／步出、内部断点、Delay、版本拒绝和原子失败回归。
- `Engine.prefab` 测试夹具使用正式 `initialize_function` 一次创建当前函数入口、返回
  和默认执行连线；其他 Command 接口保留自己的事件语义，不增加旧函数兼容。

## 验证证据

生成物根目录为 `/Volumes/App/codex/cell-blueprint-debugging-20261011`，复用
`/Volumes/App/codex/cell-blueprint-refactor/current-native-acceptance-target` 构建缓存。
Cargo 使用锁定工具链 1.99.0 和 `--locked`。

| 验证 | 结果 | 日志（相对生成物根目录） |
| --- | --- | --- |
| Blueprint / Runtime all-targets 回归 | 157 通过，0 失败 | `logs/p1-core-runtime-final.log` |
| 函数布局编译回归 | 4 通过，0 失败 | `logs/p1-compiler-final.log` |
| 应用 all-targets 检查 | 通过 | `logs/p1-app-final.log` |
| Blueprint / Runtime / Editor wasm 检查 | 通过 | `logs/p1-wasm.log` |
| 应用调试筛选回归 | 16 通过，0 失败 | `logs/p1-app-debug-current-function.log` |
| 运行宿主共享夹具回归 | 8 通过，0 失败 | `logs/p1-host-current-fixtures.log` |

筛选集存在重叠，不合并宣称独立测试总数。格式检查、文档检查（470 个 Markdown）及
差异空白检查通过。环境检查的锁定 metadata 成功，正式 EUI 字体为 10499104 字节；
环境脚本因 48 个已有 Arena／export LFS 资源未实体化失败，未扩大修复范围。
本阶段没有新的 GUI 验收；P3 接入后使用当前格式新建 QA 项目。
