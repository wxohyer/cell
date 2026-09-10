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

## 2026-09-10 审查补充：证据状态与关闭条件

本节是固定基线快照，不覆盖后续运行结果。审查代码为
`1cceb1697ded9c6017799b1225a211bb0390c376`；对应
[2026-09-09 Rust run 34363553566](https://github.com/wxohyer/cell/actions/runs/34363553566)
整体失败。以下为已读取的历史 CI 证据，不是本次文档编辑新运行的测试。

| 层级 | 基线证据 | 尚不能据此宣称 |
| --- | --- | --- |
| 环境、文档、依赖边界 | Ubuntu 的相应检查通过；文档检查报告 240 个 Markdown 文件 | 运行时正确、GUI 已验收 |
| Native Ubuntu | `cargo-fmt` 未安装，格式步骤失败，后续测试跳过 | 工作区测试通过或仅有格式差异 |
| Native macOS | 格式/Clippy 所在步骤失败，后续测试跳过；本次未单独核对其完整日志 | macOS 运行验收通过或已独立确认根因 |
| Windows Project | `cell_project` 单元测试 89 通过、15 失败、1 ignored；多个失败停在创建 fixture | 15 个独立租约缺陷、Windows Editor 测试通过 |
| Browser | driver 155 尝试启动系统 Chrome 152，会话创建失败 | IndexedDB、OPFS、Web Locks 或 HTTP 的浏览器断言通过 |
| 依赖安全 | `dependency-security` job 通过 | 业务授权、密钥脱敏、输入资源预算安全 |
| GPU / 真实交互 | 本次没有新执行；独立证据必须绑定各自提交与后端 | 普通 CPU 测试替代真实 GPU/浏览器验证 |

问题定位和证据边界见[本次审查](cell-project-review-2026-09-10.md)。
下表是待落实的关闭条件，不是新增测试已通过的声明；F 编号只属于该审查，不复用旧工作包编号。

| 审查项 | 最小回归输入 | 关闭条件 |
| --- | --- | --- |
| F01 环境与门禁 | 干净 Ubuntu/macOS runner；显式 browser/driver 路径 | fmt、Clippy、工作区测试与浏览器断言实际执行；不通过删除或跳过失败测试变绿 |
| F02 Windows 创建 | 不存在目标、已有空目录、并发创建、发布前后注入失败 | 真实 Windows 新建并重开成功；目标不覆盖；失败后的 staging/有效项目状态符合契约 |
| F03 清单预算 | 临时工程中 limit−1、limit、limit+1 清单；超长 name/entrypoints | 在完整分配和解析前有界拒绝；只读打开同样受限；失败不写入原工程 |
| F04 远程路径 | 空 ID、`.`、`..`、普通 ID、包含斜线及百分号的 ID | 非法身份在发请求前失败；合法身份不改变既定路由结构；Native/Web 同契约 |
| F05 配置脱敏 | 虚构 token 的普通/pretty Debug；含 userinfo 的 URL | 两类 Debug 都不含 token；URL 凭据被拒绝或可靠脱敏；不记录真实密钥作为证据 |
| F06 执行契约 | 同图不同轮询划分、100001 次零时间等待、长纯计算链、取消 | 共享执行器与宿主一致；等待不扣节点燃料；执行片段有可测让出/取消边界 |
| F07 IPv6 | IPv4、localhost、`http://[::1]:port/`、非本机 HTTP | 按类型判断明确允许的 loopback；保留非 loopback HTTP 拒绝规则 |
| 产品闭环 | 同一项目中编辑 UI/Blueprint、取消、提交、Undo/Redo、保存、重开 | 一次手势一条历史；旧几何/旧修订不能提交；重开恢复作者状态；实际运行输出一致 |

每份关闭证据应记录：代码提交、平台及浏览器/GPU 后端、完整命令、真实执行的测试数、
失败阶段、修复前后同输入结果。被上游步骤阻断的目标写“未执行”，不能写“无失败”。
