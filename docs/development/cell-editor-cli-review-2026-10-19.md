# Cell Editor CLI V2 源码重审

日期：2026-10-19。范围：重审并升级方案；当前只规划独立 `cell_editor_cli` 项目。
源码基线 `1b8795070bdf881076a7d85a5a5ebf85ba46d056`，工作目录
`/Volumes/App/worktrees/05de/Cell`，开始时干净且与本地 main 相同。
对比 V1 走查基线 `9649448fbc84302b27eb46522d8642b95018fe01`。

结论已经纳入[阶段计划 V2](cell-editor-cli-plan.md)，[架构基线](../architecture/cell-editor-cli.md)
保留 V1 走查并注明 V2 衔接。重审时 CLI 尚无代码实现；本报告中的“已存在”只表示当时
源码实现，不替代新入口验收。用户随后批准分阶段实现，当前 C1 进展见
[实施记录](cell-editor-cli-progress.md)，本报告不改写为实施完成证明。

## 1. 本轮范围决策

- 用户要求两种模式保留：连接 GUI 原 Session，以及独立无窗口作者 Session。
- 新增独立 Cargo package `app/cell_editor_cli`，不再先把 binary 放进 `cell_editor` package。
- CLI 复用现有 Command/ProjectSession、领域 Adapter、编译、发布、Player 和资源能力。
  GUI 全面改造、独立 Cell 开发、WebMCP、发布格式扩展、运行/渲染算法迁移不在本项目。
- 私有产品工厂、严格远端基线和通信合同属于可核实的接入前置，不能在 CLI 内复制业务实现
  来“完成”它们，也不能把它们默认为已公开。前置的最小改动须单独列出所有者和验证。

## 2. 重要发现与处理

### R1：共享运行与编译已经完成主要迁移

[run_input.rs](../../app/cell_editor/src/run_input.rs) 现在重导出 `cell_publish::input`；
[run_compile.rs](../../app/cell_editor/src/run_compile.rs) 的 18–29、52–86 行包装
`CompiledRunInput`，把 GUI context 转为现成的中立 `TrialSelection`。
[application_run.rs](../../app/cell_editor/src/application_run.rs) 的 87 行起包装共享
`cell_player::ApplicationRun`；[application_runtime_host.rs](../../app/cell_editor/src/application_runtime_host.rs)
的 32–45 行委托共享 Host。

[Player](../../player/README.md) 已拥有 UI/Scene/函数 Host、RuntimeWaker、统一
drive_frame；[blueprint_compiler](../../editor/blueprint_compiler/README.md)、
[cell_ui](../../ui/README.md)、[cell_ui_eui](../../ui_eui/README.md)、
[cell_resources](../../resources/README.md) 各自拥有唯一实现。
删除旧 C6 的再次拆内核任务，改为作者来源/产品准备工厂、CLI 服务循环与机器结果接线。

### R2：正式运行发布入口已改变

[run_release.rs](../../app/cell_editor/src/run_release.rs) 的兼容函数委托
`cell_publish::legacy_release`，输出 `.cellpack` 资源交换包。
GUI 的正式 `.cellapp` 出口是
[run_release_export.rs](../../app/cell_editor/src/project_controller/run_release_export.rs) 55–98 行，
调用 [build.rs](../../publish/src/build.rs) 的 `publish_saved_main`，注入真实 builtin/profile
合同、EUI registry 和 UI validator。

V2 将 `.cellapp` 发布与 `.cellpack` 交换分开。CLI 必须复用现有产品 options 工厂，
不可用 legacy 导出换后缀，也不能缺省 UI 校验或创造另一份内置函数目录。
发布只读，不必等待所有作者写入/导入完成，因此 C5a 可在 C3 后独立交付。

### R3：保存根 reader 已存在，但不能直接公开 Catalog

[session_port.rs](../../project/src/session_port.rs) 273–300 行已有
`saved_publication_snapshot` / `read_saved_publication_blob`，Native/Web 已实现。
[resource_read.rs](../../project/src/resource_read.rs) 的 snapshot 只核 project.view 并返回
内部 Catalog；载荷读取另按当前策略核 asset.view，核 Head、长度与摘要。

删除“可能需要新建 saved reader”的笼统任务。剩余为对外的受权、有界、分页 DTO：
不能把整份内部 Catalog 直接输出到 CLI/MCP，不能使用保存根旧权限，不能从 Content 补洞。
当前 saved 冻结仍复核 author cursor/ProjectRevision/Head，不允许因读取 saved 而删来源门禁。

复用回归源：[session_catalog_tests.rs](../../project/src/session_catalog_tests.rs) 的
674、788 行起分别覆盖未保存 main/改名/移动/创建/删除隔离，以及当前权限撤销/取消。
本轮只定位这些测试，未执行。

### R4：保存、构建和交付是三个结果

`13c17606` 修复的是 `.cellapp` 后台构建完成后，字节交给 GUI 文件选择器的时点。
[ui.rs](../../app/cell_editor/src/ui.rs) 在末次 poll_async 后交付，
[run_release_export.rs](../../app/cell_editor/src/project_controller/run_release_export.rs) 再核原 Session。
它没有改写 Project 保存、恢复或租约内核。

V2 为 ProjectSave、RuntimePublication、输出交付分别保留结果：
构建成功/目标 busy/文件取消/交付失败不能被一个 success 布尔值掩盖。保存根允许存在当前
dirty 作者状态，发布最后保存版本不隐式 Save；构建后交付也不要求重新执行作者命令。

现有 [resource_package_picker.rs](../../app/cell_editor/src/resource_package_picker.rs)
使用项目外路径、同目录暂存、同步和 rename。rename 不是 no-clobber；CLI 的默认拒绝覆盖
须作为窄输出合同实现和验证。回归来源为
[publish_handoff_tests.rs](../../app/cell_editor/src/ui/publish_handoff_tests.rs) 与
[run_release_export_tests.rs](../../app/cell_editor/src/project_controller/tests/run_release_export_tests.rs)。

### R5：automation 的原缺口仍然存在

比较两基线，Bridge binary、automation 的 engine/protocol/mcp/schema/native/mod、
GUI automation_host 和 Controller automation_port 的生产代码未变化。
Prepare/save/history 仍主要公开 published revision；engine 接收请求时才抓 author cursor。
Unix Server、回执和调度仍耦合；工具名称/codec 仍分散。

[automation_host.rs](../../app/cell_editor/src/ui/automation_host.rs) 68 行用
local_pending_operation，尚非完整 Draft 准入；更完整作者表面检查位于
[ui/application_run.rs](../../app/cell_editor/src/ui/application_run.rs) 的 current_live_gate /
current_live_gate_without_settings（138、145 行）。
V2 保留严格 context 和按操作类别准入的前置，不以 CLI 双次查询充当原子检查。
正式端口已有的局部能力直接复用，不借此启动整个 GUI Controller 重构。

### R6：作者装配与生命周期仍需窄接入

[register_session_adapters](../../app/cell_editor/src/project_controller.rs) 当前在约 5204 行，
仍是私有的 10 个 Adapter + main policy；SessionRecoveryHost 正式职责未迁出。
Project 的 accepted/save/recovery/registry/lease/lifecycle 主合同与旧基线保持。

V2 保留原 Session/Principal/游标、prepare handle、单 writer、Unknown、scope、
retained author、恢复 flush 与完整关闭证明。独立 package 不能直接访问私有装配，
也不能靠照抄注册表变成同一产品能力；D1/D3 前置要先满足。

### R7：独立 Cell 已有无窗口运行，但用途不同

[Cell 入口](../../app/cell/src/main.rs) 已有 `.cellapp` 的 inspect、verify 和 headless/ticks。
[native.rs](../../app/cell/src/native.rs) 1144 行起复用原 loader/installer/Player，仍会创建
UI 运行模型，输出为人类日志与状态行。它没有作者 Session、prepare/apply 或 CLI JSON 回执。

CLI 作者项目使用 Project；已发布项目沿现有 Cell 工作流。inspect/verify 不代表可实例化，
headless 不替代 GPU/可听验收。包加载器目前在 app/cell/package 与 prepare，
cell_release 只拥有容器，不能据其存在声称完整运行安装已是通用库。

### R8：独立项目与轻量构建要分开验收

[cell_editor manifest](../../app/cell_editor/Cargo.toml) 仍常规依赖 GUI/渲染；
[cell_player manifest](../../player/Cargo.toml) 的 hosts 启用 ui/functions/scene，
scene 带 render/eui_winit/wgpu。新 CLI 可暂时通过公开 Editor API 连接，依赖成本明确记录。
只在 CLI 自身做合理 feature 选择，不把依赖瘦身扩展为又一次全仓重构。

## 3. 检查与限制

本轮审计仅阅读源码、manifest、Git 差异和当前设计，文档执行 check_docs 与 diff --check。
未编译、执行单元测试、启动 GUI/CLI、加载发布包或检查视觉/声音；既有 Player 的 P4/P5
历史验收没有作为新 CLI 的通过证明。方案文档合入不表示 CLI 阶段已完成或功能已实现。
