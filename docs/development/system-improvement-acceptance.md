# 系统改进交付与验收

日期：2026-09-06。实施分支：`codex/system-improvement`。
本轮[批准计划](system-improvement-plan.md)的生产代码整改已落地，I7 仍保留实际平台验收门禁。
初轮生产源码为 `d598259`，下方保留初轮验证基线。随后 Mac 续验新增只读启动、领域摘要/正文读取
和窗口恢复修复，最终生产源码为 `f8dbc55`；实际结果见[Mac 系统验收](mac-system-acceptance.md)。
Windows 执行仍未完成，历史锁屏诊断不代表当前 Mac 状态。

## 交付范围

| 范围 | 已交付行为 | 证据入口 |
| --- | --- | --- |
| S1–S5 数据与授权 | 同路径 move 保留内容；单一 Head 发布、失败隔离、可重入恢复；活动/退休身份；dirty 复制；外改接收；当前作用域 ACL 和 Undo/Redo 重查 | [实施记录](system-improvement-progress.md)、project/db/storage 回归 |
| E1–E3 作者契约 | 完整目标身份、Scene 树不变量、完整 Diff 与排序、UI/Blueprint 持久 UUID、可恢复作者格式迁移 | [作者身份 ADR](../adr/0023-persistent-author-identities.md)、领域集成测试 |
| E5 路由与 Prefab | 独立单根 Definition Adapter，明确格式边界；类型化外部资源引用与依赖校验 | [Prefab 设计](../architecture/prefab-definition.md) |
| R1–R6 运行时 | 图与几何预算；纯缓存与效果执行分离；Control 脱敏和背压；骨骼拓扑；实际 HTTP 正文大小、超时与取消 | workspace、Chrome、loopback 回归 |
| A1–A3 协作入口 | 精简 AGENTS、当前架构和可执行依赖政策；领域 query/schema/affordance；绑定版本的 prepare/apply | [领域发现](../architecture/project-domain-discovery.md) |
| P1 存储成本 | Head 4 / Session 3 草稿引用；终态日志归档；只读保留诊断；基线与复测 | [性能实测](persistence-performance.md)、[状态格式](../architecture/project-state-format.md) |
| P2/P3 冗余 | 共享 eui_project 投影/验证宿主，TaskHost 提升；移除无用依赖，保留三编辑器独立布局 | [eui_project](../../eui_project/README.md)、依赖政策检查 |
| A4 固定试验 | 六类公开任务、独立 checkout、修复前失败/修复后通过、真实 patch/日志/资源指标 | [试验说明](astra-collaboration-evaluation.md) |
| I7 综合修正 | 实际旧程序拒绝、9 个 SIGKILL 恢复点；Web 验收发现并修复异步属性面板滞后；更新过期迁移夹具 | [进程恢复](process-recovery-acceptance.md)、下方综合证据 |

Prefab 当前范围不含嵌套、variant、完整实例展开/传播/Unpack。正式工作台仍是现有组合与路由骨架，
没有把它描述成已完成的 UI 画布、Blueprint 节点画布或 Scene 视口产品线。

## 自动化与实际进程

原始记录：[摘要](evidence/integration-2026-09-06/summary.json)及同目录原始输出。
原始命令输出和 unified patch 保留原有空行/上下文；仅 evidence 下这些记录关闭空白 lint，源码和正文照常检查。

| 检查 | 结果 |
| --- | --- |
| `cargo test --locked --workspace --all-targets` | 97 组，1,187 项通过、0 失败；1 项原有 release-only 字体缓存实验忽略。包含实际离屏 GPU 与 benchmark smoke，不等于窗口 QA |
| 补充只读资产回归 | 提升独立子代理回归后，主仓库 eui_project 3 项通过，严格 Clippy 通过；该新增用例不计入上方历史全量 1,187 项 |
| workspace 严格 Clippy | `--no-deps -- -D warnings`，退出 0 |
| WASM | project、三个领域、eui_project、正式编辑器及三个 Arena 检查退出 0 |
| 真实 Chrome | storage 4、project session 6、user state writer 1、HTTP 正文/取消 2，共 13 项通过 |
| 实际旧源码程序 | v1 / Head 2 / Head 3 正向控制及格式屏障拒绝；拒绝前后持久文件摘要不变 |
| 实际进程强杀 | 9 个写入断点 SIGKILL 后新写者回收旧租约并恢复；第二次恢复状态和文件不变。不是断电/控制器缓存丢失测试 |
| RustSec | 数据库 `5a0ebed`，2026-09-02 更新；漏洞列表为 0。当次维护提示及 cgmath 测试 oracle 告警见[安全记录](dependency-security.md)；cgmath 后续已移除，此行为历史扫描结果 |
| 环境与架构 | Rust 1.90.0 / Cargo.lock；100 个 LFS 对象摘要通过；依赖规则及负向用例通过 |

第一次全量运行发现旧 UI 迁移测试将 `bytes` 写入 Session 3 的引用字段，格式校验拒绝。
修正夹具后通过；现在通过正式创建入口存储旧作者格式，再重开并迁移，不放宽生产格式校验。
[第一次失败](evidence/integration-2026-09-06/workspace-first-failure.txt)与
[完整复测](evidence/integration-2026-09-06/workspace-final.txt)均保留。

## 性能与协作质量

同一 Desktop 夹具中，256 KiB 草稿的 100 次编辑写入从 105,322,505 降至 26,768,128 字节，
减少约 74.6%。两组 1000 次编辑复测完成；原实现两组都在 120 秒预算处中止，因此不计算
不等工作量的速度提升百分比。大草稿 1000 次峰值 RSS 约 262 MiB，且同工作量下 RSS 增加；
它不是内存优化成果。历史对象仍保留，retention_report 不具有删除授权或删除 API。

Astra 试跑模型由宿主元数据核实为 `gpt-6-astra/high`。六项有效用例均修复通过且无无关改动。
首次校准中的 LFS 缺失和零项测试不计缺陷检出。试跑者知道原实现，T6 补充公开，
随后补做两个新子代理的 T6 并行分工：分别修复投影、编写独立只读资产回归，主代理整合并验证通过。
[补验协议](evidence/astra/parallel-2026-09-06/protocol.json)明确所有权、需求补充和范围。
未做同文件并发冲突试验或独立人工评分；没有模型间对照，不声称效率提升。
CPU/RSS 是命令侧统计；并行穿插 GUI 工作的时段不能可靠归因模型 token 或纯推理时长。

## Web 与原生窗口

实际 Web 验收使用隔离本地 origin `http://127.0.0.1:18094` 和临时项目 `Astra 20260906`。
HTML、JS、WASM、启动图片均 HTTP 200，MIME 正确，见[资源记录](evidence/integration-2026-09-06/web-assets.json)。
启动状态与实际工作台首帧分别观察；实际创建资源、重命名到 `UI/Verified.eui`（Revision 4）、
确认删除（5）、Undo 恢复（6）、Redo 删除（7）、再次 Undo（8）、保存（9）完成。
刷新后从项目列表重开，资源仍在，UI 路由与属性正确。
[六张原始截图清单](evidence/integration-2026-09-06/gui/manifest.json)保留时间与 SHA-256；
[保存画面](evidence/integration-2026-09-06/gui/save.jpg)和[重开画面](evidence/integration-2026-09-06/gui/reopen.jpg)可直接核对。
本轮未把 GUI 复制/移动、网络限速首帧或完整作者画布编辑记为已验收。
交付时保留 `127.0.0.1:18094` 的本地 Web 验收服务与页面；HTTP 测试 fixture、临时原生诊断程序已停止。

Web 重命名曾出现目录已更新而属性面板仍显示旧名。回归复现后，在项目操作完成时立即应用绑定；
应用 40 项测试通过，实际页面再重命名时属性面板同步更新，无需另一次输入。
见[失败回归](evidence/integration-2026-09-06/inspector-before.txt)和
[应用复测](evidence/integration-2026-09-06/inspector-after.txt)。

原生程序已启动，项目/控件可访问性树和按钮切换可用，但窗口截图空白。临时日志显示 Apple M4 / Metal
持续 `Occluded`，窗口可见、未最小化且获得焦点。独立 Rounded Rect SDF 示例不经过 EUI/AccessKit，
也显示空白；系统进一步报告 `CGSSessionScreenIsLocked = true`。
这提供锁屏阻塞的证据，不能证明解锁后必定无缺陷。临时日志代码已撤掉，没有绕过 Metal 遮挡保护。
证据：[原生诊断](evidence/integration-2026-09-06/native-occluded.txt)与[锁屏标志](evidence/integration-2026-09-06/native-lock-state.json)。

## 未关闭门禁与复验入口

1. **Mac 续验**：现有正式编辑器与三个 Arena 的首帧、编辑/历史/保存/重开、只读/租约和外改冲突
   已实际执行，见[完整记录与边界](mac-system-acceptance.md)。多显示器/DPR、VoiceOver、长时性能未验证；
   当前不存在的异常 SVG/骨骼导入 GUI 入口不再作为本轮可执行验收项，不据此声称功能已实现。
2. **Windows**：本机没有 Windows 执行环境；workflow 已配置，尚无该修订的 Windows 原生测试或 GUI 结果。
3. **用户验收**：复核实际行为、六项公开输入/patch 与 T6 并行补验。更复杂的同文件冲突或模型间比较不属于本轮已证明能力。

实际生产远程 Gateway 未部署；本轮已验证客户端契约与真实 loopback 传输，不能据此宣称生产服务 E2E。
对不遵守 Cell 租约的外部写者仍无 OS 文件 CAS 保证；该并发边界已写入当前架构。

```bash
# 从仓库根目录开始；使用专门的验收临时目录。
python3 scripts/check_environment.py
cargo run --locked -p cell_project --example create_project_fixture -- /tmp/CellAcceptance.cell
CELL_PROJECT_PATH=/tmp/CellAcceptance.cell \
CELL_USER_DATA_PATH=/tmp/CellAcceptanceUser \
  cargo run --locked -p cell_editor --bin cell_editor_desktop
```

复验时沿用本页原始证据，不重新把已经通过的代码检查当成未开始工作；新的失败或源码变更才触发必要重跑。
