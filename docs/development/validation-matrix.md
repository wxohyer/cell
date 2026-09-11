# 系统改进验证入口

当前工作包和证据见[实施记录](system-improvement-progress.md)。命令从工作区根目录执行。

```bash
python3 scripts/check_environment.py
python3 scripts/check_docs.py
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
git diff --check
```

环境脚本只读取本机状态，校验每个受跟踪 LFS 资源的大小和 SHA-256，并检查锁定 workspace。
GPU 和真实浏览器可用性仍需单独运行证明。缺失资源时先检查本地 LFS 缓存，再执行必要的 checkout。

| 工作包 | 回归入口 | 运行验收 |
| --- | --- | --- |
| S1 | `cargo test --locked -p cell_storage` | 临时 Desktop 目录同路径移动保留原字节；Memory 同一契约 |
| S2–S5 | `cargo test --locked -p cell_project -p db` | 保存/重开、故障恢复与外改在临时项目执行；浏览器另验 |
| E1–E3 | `cargo test --locked -p editor -p ui_editor -p scene_editor -p cell_semantics` | 领域操作、Diff、Undo、重开；实际应用选择与编辑另验 |
| R1–R5 | `cargo test --locked -p blueprint -p math -p animation -p cell_core -p cell_console` | 有界执行、几何与脱敏；GUI/GPU 单列 |

独立 feature 检查和综合门禁见[实施计划](system-improvement-plan.md)。
修复前失败用例和修复后结果必须来自同一输入；进程 abort 的旧行为应在有超时的子进程执行。

远程传输浏览器回归使用隔离的本地流式 HTTP fixture：先启动
`python3 scripts/test_remote_http_server.py`，再执行
`cargo test --locked -p cell_project --target wasm32-unknown-unknown --test web_remote_http`，
并通过 CHROMEDRIVER/目标 runner 环境变量指定匹配的工具。fixture 仅监听 127.0.0.1:18093。
测试结束停止 fixture 进程；它不是产品远程服务。

本轮综合通过项、原始日志与仍未关闭的平台门禁见[系统改进验收](system-improvement-acceptance.md)。

## 2026-09-11 main 审查增量

修复前基线为 `946fbd1`；修复与 CI 证据见[审查记录](cell-project-review-2026-09-11.md)。
以下是新增回归入口，不代表所有平台或 GPU 已通过：

| 目的 | 命令 | 验收边界 |
| --- | --- | --- |
| manifest 刷盘不截断且可发布重开 | `cargo test --locked -p db staged_workspace_sync_preserves_manifest_and_publishes` | 必须有真实 Windows 结果；Linux 不能代替 |
| 远程配置日志不包含 Token / URL 用户信息 | `cargo test --locked -p cell_project config_debug_` | 普通与 pretty Debug 均脱敏，真实传输配置保持不变 |
| 项目恢复、租约及存储共用回归 | `cargo test --locked -p db -p cell_storage -p cell_project` | 公共 fixture 失败须先归因，不把它计作多个独立业务漏洞 |
| 浏览器配对修复 | 按[构建指南](build-and-test.md)执行 web-storage-project 各目标 | driver/browser 版本及实际 binary 一致后还要运行断言；不等于 WebGPU 验收 |
