# Cell Editor CLI C3 独立只读接入与验收记录

## 范围与基线

2026-10-19，分支 `codex/cell-editor-cli-c3`，起点 `3419bb6b`（C2 已提交）。
**C3 实现与本轮 macOS 独立只读验收已完成。** 本记录分别登记构建、自动测试、新进程读取、
无作品副作用和实际限制；提交前静态复核状态单列于下文，不扩大为双模式作者编辑完成。
C1/C2 的历史结果分别见[实施记录](cell-editor-cli-progress.md)与
[C2 记录](cell-editor-cli-c2-evidence.md)，不计为 C3 本轮通过。

实现范围为[批准计划的 C3](cell-editor-cli-plan.md#5-c3独立只读-host)：独立 CLI 经正式
Desktop Provider 只读打开项目，复用产品 Session 装配，读取 author 或 saved 来源。
D4 仅增加受当前权限过滤的有界保存根投影；领域正文仍通过原 Session/Adapter 查询。
独立写入、长期会话、保存/历史/恢复关闭、发布、运行、GUI 视图与 GPU 渲染不纳入 C3。

本机生成物统一位于 `/Volumes/App/codex/Cell-editor-cli/c3/`；最终源码与候选身份登记在
`candidate-manifest.json`，提交身份以 Git 历史与本机 `post-commit.json` 为准。

## 接入与来源合同

- `--project PATH [--source author|saved]` 选择独立只读项目；默认 `author`，与 `--instance`
  互斥。`--source` 仅用于 `--project`；不新增自报 access、author mode 或 Principal 的参数。
- Host 经 `DesktopProjectStoreProvider` 打开 ReadOnly Session，调用共享产品 Adapter/入口装配。
  access、author mode 和来源必须反映实际 Session，不能从 CLI 参数推断授权。
- author 为独立 Session 当前确认的作者视图，可包含正式恢复的 retained author root；
  ReadOnly 打开从 session_refs 恢复 Head 绑定的作者根、WorkingCopy 与历史，仍不包含另一 GUI
  尚未落盘的内存/恢复尾部，也不包含尚未确认的交互 Draft。
- saved 为最后 Published 根；未保存的 main、改名、移动、新建和删除不能混入投影。
  saved reader 仍按当前 Principal/策略授权，不能用旧保存策略授予访问。
- 只返回有界 DTO；不把受信任的内部 Catalog、Principal、恢复材料或权限数据库序列化给调用方。
  分页/读取首尾保留来源与 Revision 检查；变化时明确失败，不拼接不同根的结果。
- ReadOnly 分页基线绑定已核验的不可变 Head、来源、访问模式、Principal、当前策略、筛选条件
  与 ProjectRevision，可在同一根的新进程间继续；可写 Session 继续绑定 epoch。只读打开/读取
  校验实际加载的确切 Head 字节，同 ProjectRevision 的 retained-root 变化仍须冲突并重开。
- 只读查询不调用作品 Command、保存、Undo/Redo、恢复写入或绕过 writer lease；无 Workbench、
  窗口、GPU device 和音频设备。构建的传递依赖仍包含 Editor GUI/渲染，不等于轻量依赖完成。
- 独立 checked 写入、operation、runtime、view、`--session` 与 `session serve` 保持 Unsupported；
  raw `request` 不提供绕过入口。既有 document query 对所选文档执行正文、引用、领域关系与
  存储对象完整性校验，不代表整个项目/发布包验证，无新增 publish/validate 命令。

## 验收清单

| 门禁 | 当前结果 | 所需证据 |
| --- | --- | --- |
| CLI 参数、selector 与本地准入 | 通过已覆盖范围 | CLI 42 回归、真实 binary JSON/退出码；不存在项目上的作者写仍在打开前拒绝 |
| ReadOnly Host 与共享产品装配 | 通过 | Host 只读字段与真实十领域装配、产品 session_api 回归；不构造窗口/设备 |
| saved DTO 与当前权限 | 通过已覆盖范围 | Project 来源/权限/分页/确切 Head 回归；实际资产和领域跨进程分页；内部 Catalog 不外露 |
| author/saved 隔离 | 通过回归范围 | 未保存 main/rename/move/create/delete、saved 保存根、author retained-root；不冒充跨进程 GUI dirty 场景 |
| 新进程实际运行 | 通过下列现场 | 最终候选 40 次主体读取/拒绝、2 次活跃 writer 并行读取、2 次非法领域正文读取、2 次原生非法 UTF-8 参数拒绝，共 46 次 |
| 查询无作品副作用 | 通过已覆盖范围 | 最终候选逐进程完整指纹相同；Project 回归核作者/历史 |
| 自动回归 | 通过下列范围，环境失败与忽略单列 | Project 309 + 集成 38、CLI 42、automation 141、session_api 4；Controller 初轮 382/4 失败/6 忽略，helper 配置后定向 6 通过 |
| Native/Web 编译 | 通过 | 最终 CLI Native 候选重建通过，共享 Project/Editor wasm 编译通过 |
| 文档、格式与依赖门禁 | 通过 | check_docs、fmt、diff --check、格式登记与依赖检查 |
| 阶段提交 | 随 C3 实现与本文同批独立提交 | 实际 ID 以 Git 历史与本机 `post-commit.json` 为准 |

## 自动测试

测试使用仓库锁定工具链与 `--locked`，构建缓存位于
`/Volumes/App/codex/cell-runtime/native-target/`，临时目录为本轮 `tmp/`；常规 cargo suites 使用
`env CARGO_TARGET_DIR=/Volumes/App/codex/cell-runtime/native-target TMPDIR=/Volumes/App/codex/Cell-editor-cli/c3/tmp` 前缀，无 test-thread 覆盖。下述独立复制的 helper 测试另显式使用
`--test-threads=1`。实际 binary 运行单列，不由自动回归替代。

| 命令范围 | 本轮结果 | 本机日志 |
| --- | --- | --- |
| `cargo test --locked -p cell_project --lib --features memory-first-authoring` | 309 passed，0 failed | `logs/test-project-lib-final.log` |
| Project 集成：asset_query / author_read / desktop_open / domain_relations / entrypoint / resource_read | 1 + 6 + 11 + 12 + 1 + 7 = 38 passed | `logs/test-project-integration.log` |
| `cargo test --locked -p cell_editor_cli` | 42 passed：17 lib + 9 真实 binary process + 16 receipt，含非 UTF-8 输出回归 | `logs/test-cli-final.log` |
| 原 automation suite 的最终测试 binary，filter `automation::` | 141 passed，0 failed | `logs/test-editor-automation-final.log` |
| `cargo test --locked -p cell_editor --lib session_api::` | 4 passed，0 failed | `logs/test-editor-session-api.log` |
| `cargo test --locked -p cell_editor --lib project_controller::` | 初轮 382 passed、4 failed、6 ignored；失败环境见下文 | `logs/test-editor-controller.log` |
| 配置函数 helper 后的原 function_library_tests 定向 suite | 6 passed，含初轮 4 个失败 | `logs/test-function-library-pinned.log` |

Project 回归涵盖 author/saved metadata 与 main 隔离、当前权限、只读确切 Head 与
同 ProjectRevision retained-root 变化拒绝；CLI 回归包含本地准入、来源选择、DTO 与读取保持。
具体现场、新进程跨页和 writer 活跃读取见下节实际运行证据。

初轮 CLI metadata 检查指出 lock 需登记新增直接依赖；锁文件仅更新 CLI 的依赖名称，未升级
第三方版本或 checksum。初轮类型/Project 编译失败日志保留，最终通过结果不覆盖历史错误。

Controller 初轮四个 Native 函数库 guest 测试因缺少 `CELL_FUNCTION_HELPER_SHA256` build pin
报 `helper_manifest`；配置确切 helper 后，复用正式 Guest 执行路径的六个定向测试全部通过，
包含原四项失败；pin 仅在构建测试 executable 时设置，运行时清除相关环境覆盖，定向执行使用
`--test-threads=1`。该测试 executable 独立复制在 `native-tests/`，身份见
`native-tests/test-identity.json`。最终 automation 141 回归也在该原测试 binary 上运行。
不将“配置后定向 6 通过”改写成原 Controller 整套无失败重跑；原 6 个 ignored 仍未经运行。

## 编译与实际新进程运行

下列现场均已在 Native 非 UTF-8 路径修复后的最终候选重跑；旧候选与现场保留在
`pre-path-fix/`，不计为最终源码验收。

`cargo build --locked -p cell_editor_cli` 已通过，最终构建与源码身份见 `candidate-manifest.json`；
`cargo check --locked -p cell_project -p cell_editor --target wasm32-unknown-unknown` 已通过，见
`logs/check-wasm.log`。wasm 是受影响共享调用方编译，不代表浏览器 GUI 或 Web IPC 运行通过。

主体现场使用 `qa/Saved.cell`，来自 C2 已保存验收工程的独立副本，ProjectRevision 为 14。
`runtime-summary.json` 记录 40 个真实新进程：项目状态、capabilities、author/saved 资产与
领域分页、query/discover、main、规范路径别名，以及不存在/空/坏项目、损坏对象、输入/预算
与不支持的作者/运行/operation 拒绝。资产 limit=1 连续两页，每页和领域页均由新进程读取，
验证同一个已核验 ReadOnly 根的 cursor 不依赖原进程随机 Session 身份。

`invalid-domain-summary.json` 另补两个进程：项目/Catalog 和对象长度/摘要均有效，project
info 成功，saved document query 因 UI Adapter 拒绝非法正文而退出 1。它与主体损坏对象的
完整性失败分开记录，证明查询实际经过领域解析/校验，不能据 project info 成功推断文档有效。

`active-writer-summary.json`、`active-writer-records.json` 记录另两个独立只读进程：
验收自行启动 C2 Editor bundle，以 writable 模式打开 `qa/ActiveWriter.cell`，进程存活期间
author/saved project info 都成功，读取后 writer 仍存活，完整项目指纹保持。该场景使用的 GUI
仅是已有 writer 对照，不把 C2 binary 当作 C3 GUI 新构建验收。验收自行启动的 writer 已终止
并确认清理，退出为 SIGTERM（-15）；不将它记为正常关闭、排空写回执或 C4 生命周期验收。

`runtime-records.json` 最终合并 44 次记录，包含原参数/stdin、完整命令、stdout JSON 的原 value、
stderr/退出码及逐进程无作品变化判定。主体 `project-before.json` / `project-after.json` 与
每次读取指纹同时比较文件/目录/软链接名、文件长度与 SHA-256、文件和目录 mtime；不是仅比较
最终 Head。作者 cursor/dirty/历史的读取保持另由 Project 回归证明，未拿文件摘要冒充内存状态观测。
README 的两个输入例子保存在 `requests/catalog.json`、`requests/query.json`，直接取自成功现场。
`non-utf8-rejection-summary.json` 另登记两个进程，以原生非法 UTF-8 bytes 传参分别请求
author/saved；均返回 typed `not_found` JSON、退出 1，无 abort，QA 指纹保持。共 46 个新进程
只包含上述已记录调用；非法 UTF-8 真实项目因文件系统限制未能创建，不能计为成功打开。

实际候选为 `candidate/bin/cell_editor_cli`，141,269,280 字节，SHA-256
`b4b7e82c67ac358012cd74217adaee17309cd4f80f8628483c5d8f72eea745bc`，见
`binary-identities.json`；以上真实运行使用此复制候选，未设置函数 helper build pin。
本阶段只读 Host 不执行 guest；Native helper 执行测试的环境与结果单列，不冒充候选具备运行能力。

无窗口是本轮独立查询的运行边界：本地 Host 不构造 Workbench/窗口，也不初始化 GPU/音频。
本轮未新增视觉、GPU 渲染或听觉验收；不以 CLI stdout 代替这些产品门禁。

## 静态门禁

| 检查 | 当前结果 | 本机日志 |
| --- | --- | --- |
| `python3 scripts/check_format_baseline.py` | 通过，85 格式族、89 个信封/codec 头类型，仍为 baseline 1 | `logs/check-format-baseline-final.log` |
| `python3 scripts/workspace_dependencies.py --check` | 通过 | `logs/check-dependencies-final.log` |
| `python3 scripts/check_docs.py` | 通过，819 个 Markdown 文件 | `logs/check-docs-final.log` |
| `cargo fmt --all -- --check` | 通过 | `logs/fmt-final.log` |
| `git diff --check` | 通过 | `logs/diff-check-final.log` |

新增 CLI→Project/typed db 依赖边属于应用组合；原 CLI→Editor 理由已更新为真实独立只读
装配。不存在正式模块反向依赖 app 的新增边；依赖政策与生成图保持分别检查。
格式审计精确登记 local DTO/error-code 投影和共享 domain query 的 cursor/预算序列化，
不增加格式族、版本或宽泛豁免。初轮未登记序列化诊断保留在
`logs/check-format-baseline.log`；依赖图刷新后以最终检查结果为准。

## 当前限制

初轮运行后源码复核发现非 UTF-8 Native 路径直接转 JSON 会 panic；已修复为保留实际 PathBuf
身份，返回 `canonical_path:null` 和仅供显示的 lossy 路径，单元回归通过。真实非法 UTF-8 目录
验收在创建 fixture 时由本机文件系统拒绝（`OSError: [Errno 92] Illegal byte sequence`），
该现场在调用 CLI 前失败；日志 `logs/runtime_non_utf8-final.log` 保留原错。另两次原生参数
拒绝和本地序列化单元回归均通过；成功打开已有非 UTF-8 项目的真实路径运行仍未经验证。

EUI 构建前环境检查报告 812 个未实体化 LFS 资源，原始结果保存在本机
`logs/environment.log`，不能记为全仓环境通过。所需五个嵌入字体已单独重新计算长度和
SHA-256，均与 C2 核实值一致，见 `fonts-verification.json`；这项准备不替代本轮构建结果。
`logs/dependency-features.txt` 登记 CLI 的实际传递依赖仍包含 EUI、winit 与 wgpu；运行时
不初始化这些设备与编译依赖轻量化分别判断。

GUI/CLI 双模式编辑、保存与新进程重开闭环属于 C4；C3 只验证读取保持原作品状态。
本轮未执行 Linux/Windows 运行、浏览器 GUI 或全工作区 all-targets；共享 wasm 编译不代表这些
平台运行通过。六个 Controller ignored 未运行，完整 LFS 环境与已有非 UTF-8 项目实际打开仍有上述限制。
