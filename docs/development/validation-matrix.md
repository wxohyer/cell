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

EUI [控件按需编译](../../eui/docs/widget-features.md)须独立运行最小与全量门，
每项可选功能分别检查 Native / wasm；不能在同一 workspace invocation 里借 Editor 的
`all-widgets` 掩盖最小构建。至少执行：

```bash
cargo test --locked -p eui --no-default-features
cargo test --locked -p eui --features all-widgets
cargo check --locked -p cell
cargo check --locked -p cell --target wasm32-unknown-unknown
```

还须逐项执行九个 feature 的 `eui` 检查与共享注册表回归；完整矩阵和已知限制见
[按需编译验收](../../eui/docs/widget-features-acceptance.md)。

| 工作包 | 回归入口 | 运行验收 |
| --- | --- | --- |
| S1 | `cargo test --locked -p cell_storage` | 临时 Desktop 目录同路径移动保留原字节；Memory 同一契约 |
| S2–S5 | `cargo test --locked -p cell_project -p db` | 保存/重开、故障恢复与外改在临时项目执行；浏览器另验 |
| E1–E3 | `cargo test --locked -p blueprint_editor -p ui_editor -p scene_editor -p cell_semantics` | 领域操作、Diff、Undo、重开；实际应用选择与编辑另验 |
| R1–R5 | `cargo test --locked -p blueprint -p math -p animation -p cell_core -p cell_console` | 有界执行、几何与脱敏；GUI/GPU 单列 |

独立 feature 检查和综合门禁见[实施计划](system-improvement-plan.md)。
修复前失败用例和修复后结果必须来自同一输入；进程 abort 的旧行为应在有超时的子进程执行。

远程传输浏览器回归使用隔离的本地流式 HTTP fixture：先启动
`python3 scripts/test_remote_http_server.py`，再执行
`cargo test --locked -p cell_project --target wasm32-unknown-unknown --test web_remote_http`，
并通过 CHROMEDRIVER/目标 runner 环境变量指定匹配的工具。fixture 仅监听 127.0.0.1:18093。
测试结束停止 fixture 进程；它不是产品远程服务。

本轮综合通过项、原始日志与仍未关闭的平台门禁见[系统改进验收](system-improvement-acceptance.md)。
