# Cell Editor CLI Agent 阶段记录

用户于 2026-10-20 批准实施 [A0–A2](cell-editor-cli-agent-plan.md)，每阶段测试、实际运行、
文档同步后独立提交。原 C1–C7 历史不变；设计基线为 `30d04af0`。

## A0：结果契约与可复现计量

状态：本轮 A0 范围验收完成，代码与记录按同一阶段提交。正式 owner 为
`cell_editor::automation::agent_protocol`，CLI 只选择格式，不增加作者执行路径。

### 实现

- 输出格式 `cell.agent_reply` v1，显式 completion/effect/delivery/durability/next_actions；
  原结果完整保留在 result，原退出码保留。`agent contract` 离线提供 JSON Schema、枚举和规则。
- `--agent` 可用于既有单结果命令；默认 CLI/raw v1 保持原格式。流式 serve、batch、Recipe
  明确不套此 profile。没有自动重发、ACK、Save 或授权。
- known-Applied 与正文未交付分别表达；补齐 Save/Discard 外层省略标记的退出分类，避免把
  缺完整正文报告为成功。保留 Applied 事实，返回 1 不允许重放。
- ACK 响应与已释放后摘要分别表达；无 operation 的写入传输故障仍为未定。
- 基准记录器使用独占 invocation ID、原三流字节/hash、原进程 wait 和 monotonic 耗时，
  cold/warm 分列 nearest-rank p50/p95。Host RPC/token 未测，分类和 decision 由调用者明示。
  计量产物是测试证据，不成为作品或幂等权威。

### 本轮验证

主证据根：`/Volumes/App/codex/Cell-editor-cli/agent/a0/`。

| 类型 | 实际结果与范围 |
|---|---|
| 环境 | rustc/cargo 1.99.0，锁定元数据通过；本机 LFS cache 实体化后 894 项、0 缺失 |
| CLI 测试 | `cargo test --locked -p cell_editor_cli --tests`：125 项通过，含 4 项新 Agent contract 回归 |
| 共享协议 | `cargo test --locked -p cell_editor --lib automation::agent_protocol`：8 项通过 |
| 计量工具 | 12 项受控 Python 子进程测试通过，含不覆盖、路径逃逸、三流 hash、启动失败与 incomplete |
| wasm | `cargo check --locked -p cell_editor --lib --target wasm32-unknown-unknown` 通过 |
| Native CLI/Session | 创建隔离项目，同一原 operation 的 legacy value 与 Agent result 完全相等；实际 ACK/摘要、fully_published 与 saved 冷开通过 |
| 原进程退出 | 最终主验收原 PID 6203，真实 Popen wait=0；未以另启进程替代退出证明 |
| GUI/视觉 | 本阶段未改 GUI 输入/作品逻辑；未执行 GUI，不声称界面或像素验收通过；A2 单列真实 GUI 门 |

测试缓存：`/Volumes/App/codex/cell-runtime/native-target`；测试原日志在 `a0/20261020-01/`。
最终 Native 候选及证据在 `a0/20261020-04/`，binary SHA-256 为
`ec95b4226da12229ef49dc33134f03a56ae115148c053d394a464524bb05a3e8`。
该候选在冻结 JSON Schema 后重跑 8 次 smoke，证明同一原 operation/ACK/摘要、保存来源
冷开及原 PID 正常退出。`03` 为补齐离线 schema 前的已通过候选，不合并为独立任务计数。

### 保留的失败窗口与限制

- `20261020-01` 初次服务启动返回 Unix socket 路径超过 SUN_LEN；未形成运行 Session。
  后续改用同属 Codex 的短端点目录。此处没有修改产品传输或路径预算。
- `20261020-02` 验收脚本误把两个独立状态请求的 operation UUID 纳入相等比较，断言失败；
  已停止原服务。`03` 改为读取同一个原 operation，并保留两个早期窗口。
- 8 次现存 Native 调用属于固定 smoke，不是编辑任务成本结论；性能、schema 投影与三域编辑
  目标留给 A1/A2。计量器不证明缓存真的 cold，也不从 CLI 启动数推断 Host RPC。
- 不新增跨重启去重、完整回执持久恢复或多命令事务。A0 对未知结果只描述安全后续动作。

## A1、A2

待在 A0 提交后分别实现与验收。A1 负责发现/共享查询投影；A2 复用原 opaque plan 完成三域
编辑和 GUI/Headless 等价、冲突、保存冷开，不把 A0 结果协议通过计为作者验收通过。
