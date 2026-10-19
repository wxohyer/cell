# Cell Editor CLI 分阶段实施计划

日期：2026-10-18。状态：**待评审；本轮仅完成源码梳理与方案文档，尚未开始实现**。
架构、状态合同和模式语义以[共用架构](../architecture/cell-editor-cli.md)为准。
基线 `9649448fbc84302b27eb46522d8642b95018fe01`；实施开始时重新确认 Git 状态与源码差异。

## 1. 交付顺序

先实现可用的连接 CLI，再完成共享用例纵切，然后开放独立查询与长寿命写会话。
运行、导入导出和渲染分别接入。每个阶段形成可独立解释和回退的中文提交边界；
涉及不同风险的子阶段分开提交。没有通过退出门禁的阶段保持未完成，不拿编译代替运行验收。

| 阶段 | 交付 | 完成后的实际用途 | 前置 |
| --- | --- | --- | --- |
| C0 合同与基线 | 能力矩阵、严格 context、CLI/Host 生命周期、协议演进方案 | 固定实现范围与比较夹具 | 架构评审 |
| C1 连接模式 CLI | 正式 binary、命令目录、帮助/输出/退出码、Bridge 薄兼容入口 | 连接与查询已有 GUI；新写入口待 C2 门禁 | C0 |
| C2 共享应用服务 | 同一注册表、核心作者用例、operation/source 合同；GUI/Bridge 同步切换 | 开放严格基线的连接编辑，为无窗口提供共享路径 | C1 |
| C3 独立只读 | HeadlessHost、Provider 打开、查询/发现/校验 | 不启动 GUI 检查项目 | C2 |
| C4 独立编辑闭环 | serve 会话、prepare/apply、save/history、恢复/关闭、batch | 无 GUI 完成三域编辑与保存重开 | C3 |
| C5 资源与发布 | 生命周期补齐、正式导入、已保存运行包导出、recipe 接入 | 自动化资源制作与发布流水线 | C4；只读导出部分可基于 C3 |
| C6 运行与调试 | 先逻辑运行，再具备真实 Host 的 UI/Scene profile | 无窗口运行测试和诊断 | C4；按 profile 分交付 |
| C7 产品化 | 打包、平台门禁、依赖整理、全链路验收 | 可安装、可脚本化、文档完整的 CLI | 已承诺的能力阶段 |

**C4 是双模式作者编辑首版的交付点。** C1 只完成连接能力，不称为两种模式完成；
C3 只完成独立只读，不称为独立编辑完成。C5/C6 分别报告已支持的资源类型和运行 profile。

## 2. C0：合同、基线与验收夹具

工作：

- 按当前 Request、schema、Adapter affordance 和 GUI 实际入口建立逐项映射，列出支持、授权、
  当前可用性、是否影响作者历史、是否需要 GUI/运行/GPU。不能把 ProjectCommand 全枚举直接开放。
- 固定 expected_context 的身份、published revision、author cursor 和 document revision 规则；
  设计来源一致的查询/分页、缺少必要基线的拒绝，以及旧客户端的明确升级路径。
- 冻结命令族、selector 互斥、JSON 信封、退出码、默认等待、async/Unknown/ack 语义。
- 固定 serve 前台会话、断连、close/save/discard、信号、恢复候选与 writer lease 合同。
- 记录当前 GUI 与 Bridge 在同项目上的代表操作，创建 Blueprint/UI/Scene/Prefab 夹具。
  另设 retained-author、脏项目、权限不足、外改和租约占用夹具。
- 整合 Native/Web 共用工具提案的相同工作项；评审通过后记录 ADR，不新建第二个 Tool Engine。

退出门禁：文档可审阅、每个高风险合同有后续回归映射；识别到的旧文档时态与实际源码分开记录。
本轮提交的架构和计划是评审输入，不意味着 C0 的协议冻结和运行基线已完成。

## 3. C1：正式连接 CLI

实现：

- 在现有 app package 新增 `cell_editor_cli` binary，参数层和工具映射抽为复用模块。
- 为已有能力提供分组命令、`--file`/stdin JSON、`--json`、help 和稳定退出码。
- `instances` 与 `--instance` 严格绑定启动身份；错误连接不启动或接管项目。
- `cell_editor_bridge` 委托同一解析/请求实现，保留旧参数、JSON 信封、MCP 名称及旧入口
  Pending 交接/退出行为；MCP 的协议 stdout 保持纯净。
- 等待沿原 operation；异步明确返回已交接，等待超时保留 Pending/原 ID，返回未确定退出码，
  不自动 ack/replay。输出保存原结果，区分 AcceptedInSession 与保存。

验证：参数/有界输入/机器输出回归；CLI 与旧入口对同一运行窗口查询结果一致；用现有 Bridge
在真实 GUI 中执行准备、应用、保存作为行为对照，核实际投影更新。测试断连后查询原 operation。
本阶段整理入口时保持既有协议；C2 的严格基线变化单独交付和标注。新 CLI 可先公开连接/查询，
写子命令的正式开放以 C2c 完整基线回归为门禁，不把现存 query→prepare 缺口作为新能力规格。

## 4. C2：共享用例纵切与完整前置条件

建议分为三个可回退子阶段：

| 子阶段 | 迁移 | 同时修改的消费者 | 退出门禁 |
| --- | --- | --- | --- |
| C2a 装配与 Session 绑定 | 提取 `register_session_adapters`、入口政策、服务绑定及 generation；Controller 保留展示部分 | GUI 项目打开/创建、Bridge | 同项目/同 Adapter 集合与权限；生命周期迟到结果归原项目 |
| C2b 作者用例 | CreateAsset、正式领域 Action、保存、Undo/Redo 与结果消费提为共同应用用例 | GUI 和 Bridge 同时委托 | 同一输入得到等价完整 Diff、Revision/EditCursor、错误与历史；无并行写实现 |
| C2c 工具执行与来源 | 从 engine 分离 native Server、operation/prepare store、共享 async dispatch；加查询 context 和提交前置条件 | CLI/MCP schema、GUI Host、所有受影响脚本 | query→prepare 与 prepare→apply 两个窗口都拒绝旧来源；不按当前游标补齐 |

调度复用 ProjectTaskHost 的平台模型；串行化/Busy 语义由共同用例定义，GUI Draft gate 通过
窄 Host 能力输入。没有 ProjectSession 的生命周期命令沿原 `ProjectLifecycleCommands`，
不能伪造 ProjectId/Revision。作品正文与内核仍留在 Project/领域 Adapter。

验证：默认 memory-first 与已有 PublishedOnly/ReadOnly 能力分支；权限/来源变化、只读拒绝、
同 ProjectId 换 Session、prepare 重复消费、过期计划、回执容量、Unknown、迟到成功与 ack。
校验工具目录、CLI help、schema、codec、请求校验与格式机器登记一致，避免更新执行合同后
仍对客户端发布旧输入形状。C2c 通过后开放 C1 已整理的连接写命令。
保留已有 Native 自动化回归；共享模块 wasm 编译，GUI 实际 Draft 确认/取消/Undo/保存重开。

## 5. C3：独立只读 Host

实现：

- HeadlessHost 经现有 DesktopProjectStoreProvider 打开 ReadOnly Session，调用同一产品装配。
- `--project` 支持项目/资产/领域查询、能力发现和正式校验；输出当前 access/authoring mode
  及数据来源。缺少 saved-only 查询端口时先补正式 QueryPort，不能读裸文件代替。
- 不创建 Workbench、窗口、GPU device 或音频设备；进程处理完整读取结果后清理退出。
- Headless 支持的能力由实际装配返回；GUI 专属 view/Inspector 操作明确 Unsupported。

验证：真实项目的新进程查询、空项目/坏输入、只读权限、writer 活跃时读取、规范化路径与别名、
外改/读取期间版本变化、有界分页、retained-author。核实项目文件、dirty 与历史未被查询改变。
记录无窗口运行证据；当前同 package 依赖仍较重，不用运行成功宣称已完成依赖瘦身。

## 6. C4：独立编辑、保存、恢复闭环

### C4a 长寿命会话与统一作者命令

- `session serve --project ... --write` 前台持有正式可写 Session，复用 provider registry/lease。
- 服务端点明确标识 host_kind、启动身份与项目绑定；`--session ID` 精确连接，
  不把只提供 project path 当成隐式打开/接管另一个 writer。
- prepare、apply、operation、save、Undo/Redo 均进入 C2 共用层；同一会话内保留 opaque plan。
- GUI 已占写租约时拒绝独立 writer；连接原 GUI 的能力继续可用。

### C4b 关闭、恢复与失败结果

- 已接受、已同步恢复材料、已保存分别投影。显式 save 使用原正式冻结发布和 saved_through。
- 保存区分 Project/Document/Settings，手动 Checkpoint、自动 Preserve 与 UndoSave 保持原合同；
  测试局部保存不发布其他 dirty，保存期间后续编辑保持真实未保存前缀。
- 复用现有 SessionRecoveryHost 与自动保存调度能力，由无窗口 Host 驱动恢复 flush 并消费回执；
  不复制恢复日志或用固定 sleep 假定同步完成。默认只显式保存，自动保存需明确配置。
- close 先排空写回执，再核完整 Session/cursor 的 `session_is_fully_published`，
  不能只检查 dirty 文档；待发布目录/设置或未知 publication 同样阻止释放。
  未发布状态要求明确保存/放弃；无法确定写结果时保留原 Session 和请求，继续查询/恢复。
- 客户端断开不中断已交接命令；取消只停新工作并排空既有结果。服务终止、恢复材料刷新、
  旧 session 退休复用原生命周期，停止信号不直接 drop 写 future。
- 通过正式候选发现、校验和用户明确选择完成恢复，保留外改与损坏材料诊断。
  若当前端口缺少关闭/丢弃能力，先在相应现有权威层补窄合同，不能在 CLI 删除恢复文件实现。

### C4c 批处理与端到端等价

- `batch --file` 只连接已存在的 GUI/headless session；输入有界，每步明确基线与结果依赖。
  前一步结果可作为后一步新查询/构造的来源，禁止改写一份旧请求的基线来强行继续。
- 默认首错停止并报告成功前缀；没有整批原子承诺。显式保存步骤决定发布时点。
- Blueprint/UI/Scene 各至少完成一次结构操作和一次字段修改；内嵌 Blueprint 使用原 owning asset。
- 覆盖 Undo/Redo、保存、关闭、新进程重开，再用真实 GUI 打开 headless 生成的作品核对。

退出门禁：两种模式下同基线/权限/参数的完整语义结果一致；随机 ID 按映射比较。Query、Draft、
prepare 不改作者权威；确认一次事务。验证一次命令失败不能丢失先前已接受修改。
实际保存失败、未知发布、租约冲突、恢复重开必须有回归，不能只有 happy path。

## 7. C5：资源操作、运行包与配方

按独立能力交付：

1. 项目 Create/Import 和资源导入：移用现有 lifecycle/import preparation、source handle 与
   正式原子候选图；Native 路径解析/读取留在 adapter。导入取消与暂存清理须排空回执。
2. 已保存运行包导出：复用 `run_release::publish_saved_main` 的 SavedPublished 冻结、
   完整依赖核验、编译和发布报告；保存失败或 dirty 状态不能被导出隐式补救。
3. `render inspect/render`：复用 recipe preparation/job，保留专用 binary；
   不改变来源资格、GPU/OIDN 能力、资源预算、输出不覆盖与最终 report 成功标记。

验证：导入来源预算/权限/冲突、完整 Diff、Undo/Redo、取消及保存重开；
导出与渲染前后作者状态不变；CLI 与原入口输出按适用的结构/像素标准比较。
真实 GPU 与 CPU 检查分别记录，不能继承既有配方 CLI 的历史运行结果作为新接线验收。

## 8. C6：无窗口运行和调试

第一子阶段接纯逻辑 Blueprint profile：复用 run_input、run_compile、ApplicationRun、
RunSession、函数目录及授权。先移除纯编译/试跑目标对 frontend 编辑上下文的依赖，使用已有
完整来源身份定义窄目标。冻结入口/依赖/函数包后执行，设时间、步数、输出和内存预算。
输出/暂停/继续/停止/调试通过共享 Runtime 用例，不经作者 Command 伪装执行状态。

第二子阶段按需求接 UI/Scene 真实 Host。先识别无窗口模型能力与必须有呈现设备的能力，
有需要再注入 offscreen GPU/音频实现。profile 不支持的效果在运行前拒绝；不得用空 Host
返回成功，不能把有状态运行测试等同于窗口视觉/听觉验收。函数 helper 的打包与隔离也须验证。

退出门禁：同冻结来源的执行输出、错误、预算、取消和对象身份一致；运行不写作者历史；
每个 profile 有真实运行证明。只完成逻辑 profile 时，UI/Scene 完整运行保持单独未完成状态。

## 9. C7：产品化与平台验收

- macOS 安装/打包正式 CLI、Bridge 兼容入口、所需 helper；从安装位置启动，不依赖源码目录。
- 按实际部署需求建立 Linux/Windows 构建与运行门；IPC 缺失单独报告，不改成未经设计的 TCP。
- 根据测得的依赖闭包拆 feature/package；功能已共用后再瘦身，持续保证默认 GUI 和 wasm 构建。
- 更新帮助、自动化文档、README、能力矩阵、协议机器登记与阶段证据；不写未实现命令示例为现状。
- 对首版承诺范围执行 GUI/attach/headless 全链路验收，并记录未实现的 profile/平台。

## 10. 验证与生成物约定

本轮文档运行 `python3 scripts/check_docs.py` 与 `git diff --check`。
后续实现先读锁文件/工具链并运行环境检查，遵守[验证矩阵](validation-matrix.md)。
验证命令示意，新增命令与 feature 名须以实际 manifest 为准：

```bash
python3 scripts/check_environment.py
python3 scripts/check_docs.py
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
cargo test --locked -p cell_editor --lib
cargo test --locked -p cell_project --features memory-first-authoring
cargo check --locked -p cell_editor --target wasm32-unknown-unknown --lib
git diff --check
```

每阶段先跑受影响包/模块，跨 crate 调整补调用方；最终默认切换按风险运行
`cargo test --locked --workspace --all-targets`。新 binary 还需进程级退出码/stdio/断连回归。
涉及 feature 分支时补 Project feature-off/PublishedOnly 的相应检查，不能假定另一次 app
构建启用的 feature 会自动作用于单独的 Project 测试命令。
一次通过后不无理由扩大或重复测试；环境阻塞保留原错误并完成其它门禁。

| 证据 | 必须独立报告 |
| --- | --- |
| 编译 | Native、wasm、feature/package 选择与源码身份 |
| 测试 | 用例范围、结果、失败与未验证项 |
| 实际运行 | GUI、连接 CLI、独立 CLI、保存重开、运行 profile |
| 视觉/听觉 | GUI 实际投影、渲染图像、涉及音频时的实际效果 |
| 生成物 | binary/helper 身份、日志、请求/回执、QA 项目、输出路径 |

可控生成物统一放 `/Volumes/App/codex/Cell-editor-cli/` 下按阶段分目录，包括 build cache、
QA 项目、日志和截图。正式文档/需要版本控制的证据遵循仓库位置；当前文档阶段不创建
运行生成物。源码改动前保留用户已有修改，不提交无关文件。
