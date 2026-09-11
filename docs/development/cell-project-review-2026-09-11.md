# Cell main 工程审查：2026-09-11

> 审查基线：`946fbd1466c585ee43ef2fb513af465298eb2b1c`（main，四冲程 MVP 增量）。
> 交付：[PR #141](https://github.com/wxohyer/cell/pull/141)，分支 `audit/main-review-2026-09-11`；未直接修改 main。
> 范围：全库文件/依赖规模盘点，核心高风险调用链静态审查，已有 CI 失败归因，小修复及定向回归。
> 不是 31.8 万行逐行穷尽证明，也不是完整渗透测试、跨平台 GUI 或 GPU 验收。

## 结论

Cell 已经不是单一蓝图画布实验：项目会话、持久化、语义/权限、EUI、领域编辑器、共享执行器和三维链路
已有实质实现。当前首要问题不是立刻删 crate 或另写渲染引擎，而是让已有能力在同一套权威、版本和
验收规则下稳定闭环。结构分层较明确，但接口一致性与实际平台门禁仍落后于功能增长。

本轮处理四项小修复：Windows 工作区刷盘句柄、远程配置 Debug 凭据泄露路径、minimal 工具链缺检查组件、
Chrome/ChromeDriver 实际 binary 绑定。协议级远程校验、文件输入预算和输入意图迁移保留为明确后续任务，
没有借“顺手修 bug”重写事务或放松失败检查。

## 1. 工程规模与口径

使用固定提交的 `git ls-tree -rlz HEAD` 盘点全部 blob，再在隔离 checkout 统计文本；取得的 2,033 个文件
逐一按 Git blob 哈希核对。库存工作流为 [Run 34551528128](https://github.com/wxohyer/cell/actions/runs/34551528128)。

| 指标 | 基线统计 | 解释 |
| --- | ---: | --- |
| Git 跟踪文件 | 2,033 | 不含 `.git`、构建产物、忽略或未跟踪文件 |
| Rust 文件 | 693 | 全仓库 `.rs`，包括测试/示例 |
| Rust 物理行 | 318,268 | 含空行、注释和测试；不是生产逻辑 SLOC |
| Workspace 成员 | 40 | 依根 Cargo.toml |
| Cargo.lock 包 | 519 | 40 个本地包，479 个带来源的外部包条目；不是 479 个直接依赖 |
| 测试属性文本匹配 | 2,077 | `#[test]` / wasm_bindgen_test 属性计数；不是展开后或实际通过的测试数 |
| Markdown | 248 文件 / 29,306 行 | 历史文档和设计材料均包含 |
| Git 跟踪 blob 内容 | 19,317,222 字节，18.42 MiB | LFS 位置统计的是指针，不是资源实体 |
| LFS 指针 | 188 个 | 指针字节合计 24,437 |
| LFS 声明的资源大小之和 | 47,284,795 字节，45.09 MiB | 未下载、未按对象去重，仅据指针声明 |
| 用声明资源替换指针后的逻辑大小估计 | 63.49 MiB | 不代表磁盘占用、历史仓库、安装包、Wasm 或 `target/` 大小 |

### 主要源码分布

| 目录 | Rust 文件 | 物理行 |
| --- | ---: | ---: |
| eui | 153 | 87,479 |
| app | 49 | 40,203 |
| project | 86 | 38,886 |
| eui_components | 40 | 32,460 |
| scene_editor | 24 | 15,735 |
| render | 34 | 14,824 |
| three_d | 30 | 10,553 |
| ui_editor | 12 | 7,676 |
| three_d_tools | 11 | 5,474 |
| db | 14 | 4,134 |
| eui_winit | 5 | 3,149 |
| blueprint | 7 | 2,176 |

EUI 与组合控件合计占 Rust 物理行约 37.7%。这是投入分布，不是冗余率。
集中度热点包括 `app/cell_editor/src/project_controller.rs`（5,263 行）、`ui_author_view.rs`（4,716 行）、
`ui.rs`（3,491 行）与 `eui_components/src/view_grid.rs`（3,083 行）。这些数字包含内联测试；
不能仅凭文件长就判为坏设计，但应作为职责拆分和回归成本的优先观察点。

## 2. 已有架构基础与历史问题复核

[ProjectSession](../../project/README.md) 已把 Command、Revision、Diff、Domain Adapter、工作副本、
历史和联合发布集中在项目层。Desktop/Web 端口与受管恢复不是空设计；`db` 负责目录/不可变资源内核，
`cell_storage` 负责字节端口。继续坚持这一权威链，不为编辑器、三维或 Agent 再造保存器和作者历史。

[正式编辑器 BlueprintRunState](../../app/cell_editor/src/blueprint_runtime.rs) 通过
`compile_runtime_graph` 接入 `blueprint::Executor` / `FlowExecution`，并绑定项目、资产、项目版本和文档版本。
版本变化会取消旧运行，Delay 非阻塞，使用共享执行预算。因此不能沿用“正式编辑器仍有独立第二执行器”
的笼统旧结论；这不等于所有运行/交互组合已经验收。

[ProjectLifecycleCommands](../../project/src/lifecycle.rs) 已提供 Host 主体/策略绑定的 Create；正式控制器、
scene-demo、三维验收生成器已接入。CreatedNeedsOpen / Unknown 保留创建发布的不确定性，不伪造创建前的
ProjectRevision/Undo。`trusted_local` 是本地可信宿主能力，不是远程身份认证。EBC-2 应为部分落地，不能继续
全部标为未实施，也不能把删除等其余入口一起宣布完成。

[三维进展](engine-courseware-3d-progress.md) 已包含 S10 的单模型四冲程阶段播放、五个片段及保存重开生成器。
本次不重新认证原有 Metal 证据；S5–S10 实际动画画面/录屏和浏览器 WebGPU 仍按原记录补齐。

## 3. 本轮小修复

### FIX-1：Windows 创建项目的 manifest 刷盘失败

位置：[db/src/project_layout.rs](../../db/src/project_layout.rs)，`sync_workspace`。
原实现 `File::open(project.json)?.sync_all()` 取得只读句柄，Windows FlushFileBuffers 需要可写句柄。
基线 Windows 项目测试中的多项 lease/provider 失败实际上停在共同的工作区创建 fixture，不能解释成
十五种租约算法错误。

改为 `OpenOptions::new().write(true).open(...)` 后刷盘，不设置 create/truncate，不吞 PermissionDenied。
Unix 目录刷盘逻辑保持不变；不因此声明 Windows 目录持久性与 Unix 等价。
新增 `staged_workspace_sync_preserves_manifest_and_publishes`，验证原字节保持、暂存不提前发布和发布后重开。
规范依据：[Microsoft FlushFileBuffers](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-flushfilebuffers)。

### FIX-2：远程配置 Debug 可输出凭据

位置：[project/src/remote_http.rs](../../project/src/remote_http.rs)，`HttpRemoteProjectConfig`。
原派生 Debug 包含 `bearer_token`，URL 也允许携带用户名/密码。日志打印配置时可能直接暴露这些字段；
本次没有发现或声称发生过实际凭据盗用。

实现手动 Debug：Token 显示 `[REDACTED]`，URL 的用户信息从诊断副本去掉；真正请求配置完全不变。
新增 `config_debug_redacts_credentials_without_mutating_transport_config` 和
`config_debug_preserves_unconfigured_token_diagnostic`。这是配置诊断的修复，不是所有日志链路已安全的保证。

### FIX-3：minimal Rust 工具链缺少 CI 组件

位置：[rust-toolchain.toml](../../rust-toolchain.toml)。Rust 1.90.0 和 Cargo.lock 均不升级；显式添加
rustfmt/clippy。基线 Linux 在 `cargo fmt` 即退出，后续测试根本没有执行。不能把 CI 文件列出测试命令
当成这些测试已通过，也不通过删除 Clippy 或忽略退出码制造绿色。

### FIX-4：浏览器测试使用了错误的 Chrome binary

位置：[Rust 工作流](../../.github/workflows/rust.yml)。基线日志中 ChromeDriver 155 实际启动了
runner 预装的 Chrome 152（`/opt/google/chrome/chrome`），session 创建失败，未执行浏览器断言。
修复使用 setup-chrome 的 stable 安装输出，记录路径/版本，校验主版本，然后显式设置 CHROMEDRIVER 与
WASM_BINDGEN_TEST_WEBDRIVER_JSON 中的 `goog:chromeOptions.binary`。
Windows 持久化测试同时加入 db，确保工作区回归本身进入门禁。

## 4. 仍未修复的设计缺口

| 编号 | 优先级 | 证据与风险 | 建议和退出验收 |
| --- | --- | --- | --- |
| R-1 | P1，远程开放前 | `remote_session_handle` 只检查协议版本；`replace_state` 直接覆盖缓存，未集中验证 Manifest/Catalog/Explorer 身份和版本一致性。普通 execute 不核对回执 command_id 与请求 ID | 统一 remote-state 校验，绑定项目、会话、请求与版本；错误身份、错回执和乱序旧响应不改变本地可见状态 |
| R-2 | P1，异常输入可靠性 | `ProjectWorkspace::open_versioned` 与 `lease::read_record` 用无字节上限的 fs::read 读取 JSON；损坏或恶意本地项目可先耗尽内存再进入领域校验 | 统一读/写/迁移/探测预算，先有限读取，再检查字符串/集合数量；超限明确拒绝且不改最后有效工程 |
| R-3 | P1，发布/合并门禁 | 基线原生综合与浏览器门禁未完成，Windows fixture 大量失败；工具修复后仍须观察实际测试，不可据配置推断绿色 | 固定提交记录 fmt、Clippy、单元/集成、Wasm 编译、浏览器运行各自结果；剩余失败显式阻止宣布全平台通过 |
| R-4 | P2，跨设备与 Agent 一致性 | SceneInteraction 仍解释 Primary/Secondary drag、Wheel、PointerButton；SceneUi::begin_input 仍消费聚合 pointer 状态 | 收敛为 begin/update/confirm/cancel 等设备无关意图；同帧顺序、IME/键盘与指针等价、取消零提交、确认一次事务可测 |
| R-5 | P2，维护与性能 | App 组合控制器与作者视图持续集中职责；crate 依赖检查发现不了同一 crate 内的输入/写入旁路 | 先按命令派发、任务完成、投影和 RunState 拆内部模块，不拆出第二会话权威；补迟到 Applied、关闭/切换和冲突回归 |
| R-6 | P2，产品闭环 | 三维生成器/CPU 测试、历史 Metal 回读、浏览器存储测试证明不同层次，不能互相替代 | 选一个四冲程课件，在真实 Native/WebGPU 执行编辑→播放→停止→Undo/Redo→保存重开；记录后端、截图/录屏与失败阶段 |
| R-7 | P2，持续增长 | 现有性能脚本/工作流不能自动证明发布包、首次加载、交互尾延迟与资源释放处于预算内 | 对固定项目记录发布包/Wasm 压缩大小、冷启动、交互 P95、CPU/GPU 时间、峰值内存和缓存回收；分别标实测与建议预算 |

### R-1 的范围必须说清楚

Prepared 路径已经检查请求/preview 摘要绑定、command_id、expected_revision、token 限长，Apply 已检查
plan 所属 handle、回执命令 ID 和 Applied Diff。Domain query 也有项目/资产身份、schema 和返回字节检查。
问题不是“远程什么都不校验”，而是这些保障没有覆盖普通 execute、open 与所有缓存状态替换。
若服务器实现错误或并发响应乱序，当前缓存缺少统一拒绝不一致状态的边界；本次是静态可达路径分析，
没有证明生产服务可被越权利用，也没有修改尚需协调的服务器协议。

建议回归至少包含：错误 ProjectId、Catalog/Explorer 不一致、错误 command_id、两个响应逆序返回、
冲突/不确定结果后的显式重新同步。真实服务端授权不能由客户端验证或本地 trusted_local 替代。

### R-2 不应只补一个随意的魔法上限

Blob/HTTP 已有部分读取预算，而外围 Manifest/lease 是不同入口。应确保合法写出的最大 Manifest 仍能重开，
迁移和错误恢复遵循同一上限；仅在 read 上限制、write 继续无限生成会创造新的“保存后打不开”。
因此本轮记录缺口而不仓促修改文件格式兼容性。常规用户工程并不必然触发该问题。

## 5. 验证证据

### 修复前：main 946fbd1

[基线 Rust Run 34550740298](https://github.com/wxohyer/cell/actions/runs/34550740298)：

| Job | 已观察结果 | 不能据此推断 |
| --- | --- | --- |
| native / Ubuntu | 环境/文档/依赖检查通过；cargo fmt 因缺 rustfmt 失败 | workspace 测试和 Wasm 检查未执行，不是通过 |
| native / macOS | 格式/Clippy 步骤失败，后续综合步骤未执行 | 不代表历史 Metal 验收失效，也不代表当前综合通过 |
| windows-project | cell_project 单元 90 passed / 15 failed / 1 ignored；多项在创建 fixture 拒绝访问 | 不是十五个独立 lease 漏洞；后续编辑器库测试未执行 |
| web-storage-project | 测试二进制编译后 driver/browser 配对失败 | 浏览器断言未执行，尤其不能声称 WebGPU 通过 |
| dependency-security | cargo audit job 通过 | 仅是该次依赖公告检查，不是业务安全证明 |

### 本轮修复验证

源码修复提交 `2c9bbadac3de97c992b2c5bada74999c97a4302b`；CI 配置提交
`042ec310ed7ae2fbaeff990f9084e379aa18062d`。定向回归为
[Run 34552171734](https://github.com/wxohyer/cell/actions/runs/34552171734)，正式 PR CI 为
[Run 34552258633](https://github.com/wxohyer/cell/actions/runs/34552258633)。
已取得的定向结果：Linux 与 Windows 的 `cargo test --locked -p db -p cell_storage -p cell_project`
均通过；两平台运行的三个包 wasm32 cargo check 均通过。Linux 文档检查、依赖策略单元与依赖图检查也通过。
PR CI 中浏览器的七个测试目标（remote_http、storage、import_staging、import_graph、publication、session、
user_state_writer）已全部执行通过，dependency-security 也通过；Windows 的持久化步骤通过。
PR 首次原生格式检查发现本轮新增 db 回归断言的一处换行不符合 rustfmt，本轮随文档提交修正；
不是将该格式问题归咎于原有代码。完整 Clippy/workspace 和 Windows 编辑器库的最终结果仍须按日志确认，
不能把已通过的定向持久化和浏览器测试扩大为全库或 GUI/GPU 通过。

本次审查容器没有 Cargo/实际窗口或 GPU 后端；编译和回归通过 GitHub Actions 执行。
没有运行用户真实生产项目，没有测量安装包或 Wasm 下载体积，没有执行 GUI/Metal/WebGPU 动画验收。
不会把旧文档的通过项累计成本次重新跑过的测试。

## 6. 下一步优先三项

1. **先建立可依赖的工程门禁。** 验证本 PR 的 Windows 创建/租约、浏览器真实会话和原生综合；拆分环境失败、
   格式失败与功能失败的证据。不要继续让长期红色 CI 稀释错误信号。
2. **封闭边界，而不是扩展第二套系统。** 收敛 R-1/R-2，补恶意/损坏输入与错误远程响应的无副作用测试；
   同时按 EBC-1/EBC-2/EBC-3 渐进迁移，不大范围重写协议和输入栈。
3. **用一个真实课件证明产品闭环。** 在已冻结的四冲程单模型范围内验证 UI/Blueprint/Scene、权限、取消、
   Undo/Redo 与保存重开，并在 Native/WebGPU 各留一份实际证据，再决定下一轮渲染投入。

同步更新入口：[构建与测试](build-and-test.md)、[验证矩阵](validation-matrix.md)、
[边界收敛](editor-boundary-adoption.md)、[三维记录](engine-courseware-3d-progress.md)、
[db](../../db/README.md)、[project](../../project/README.md) 和[文档中心](../README.md)。
