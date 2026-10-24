# P0 独立验收证据

2026-10-23。本轮结论：**P0 的有界观测、操作清单与代表性 Native/Web 作者链路通过限定验收**。这是后续重构的当前基线；尚未实施 P1 的性能改善。

证据根：`/Volumes/App/codex/cell-large-document-p0/`。大日志、JSONL、截图、项目副本与构建缓存均留在该目录或既有 `/Volumes/App/codex` 构建缓存，不进入 Git。

## 候选、输入与构建

- 基线：`e2bb9cbd834e37427102f417648e6c418f7f67fb`，`codex/large-document-p0` 的未提交 P0 工作树。Cargo.lock 仅为 cell_project 加入 workspace 已有 web-time；Rust/Cargo 1.99.0，使用 `--locked`。环境与全部受跟踪 LFS 实体校验通过。
- MacBook Air / Apple M4 / 10 核 / 16 GiB。Native 使用正式 `package_macos_app.py cell_editor --release`，default features 包含 memory-first-authoring/pathtrace，正式函数 helper 与签名；隔离 bundle `dev.cell.large-document-p0.final.on`，每例独立项目与 `CELL_USER_DATA_PATH`。
- 固定 Native profile：opt-level 3、debug 0、strip none、LTO false、codegen-units 16。包位于 `native-final-package/Cell Editor.app`。Web 使用正式 Trunk 0.21.14 / HTML release 入口，真实 Chrome / BrowserWebGpu，隔离 origin `http://127.0.0.1:18530/`。
- 原始 Parabola 的 28 个文件及 r11 ZIP 在结束时重新逐项核对大小与 SHA-256，均未变；`original-integrity-final.json`、`original-baseline.json` 保存明细。所有作者操作只发生在 QA 副本或隔离 origin。
- `final-production-source-sha.json` 原样保留；`final-delivery-source-manifest.json` 明列其后两处差异：`project/src/lib.rs` 仅 rustfmt module 排序；`authoring_diagnostics.rs` 仅 cfg(test) 共享锁及其格式化。Native Core 已开始编译后发生前者，Web 第二次 Cargo 消费新排序；cfg(test) helper 不进入 Native/Web production。没有声称逐文件编译读入时间或完全 bit-for-bit 的最初源冻结。最终测试二进制包含共享锁与修正后的 fixture，并通过默认并行测试。

## 自动验证

| 门禁 | 结果与可复核入口 |
| --- | --- |
| 默认关闭、bounded/drop/totals、显式 CID、跨线程/替换 capture/旧 Arc 绑定 | [独立 recorder 测试](../../../project/tests/authoring_diagnostics.rs)，1 项通过；`logs/diagnostics-test-handle-final.log` |
| off/on 作者正文、catalog metadata、历史、encode/open 次数一致；热编辑与 Undo/Redo 不增加全文物化 | [Core 同源 fixture](../../../project/src/session_history_body_diagnostics_tests.rs)，1 项通过；`logs/diagnostics-semantic-test-r3.log` |
| 迟到 epoch/span/export、立即空 observer、新旧 capture 隔离、固定 8 桶/128 帧 ring/无效时间 | [app 诊断测试](../../../app/cell_editor/src/authoring_diagnostics_tests.rs) |
| 迟到 revision、完整 project/asset、session generation、cursor 身份拒绝 | [Controller 观测测试](../../../app/cell_editor/src/project_controller/authoring_observation_tests.rs)；与上两项在同一最终二进制默认并行运行，3/3 通过；`logs/app-diagnostics-tests-final-parallel.log` |
| 既有 Core 定向回归 | desktop_session_edit 1、protocol 1、session_edit 2，共 4 项通过；`logs/core-regression.log` |
| 正式 Adapter/Registry 运行时清单 | [fixture](../../../app/cell_editor/tests/p0_operation_inventory.rs) 2/2 通过；10 Adapters / 182 unique operations / 77 author tags / 32 consumer boundaries 精确校验通过。ImportRecord 的无语义 schema 显式记为空，不吞其它 Adapter 错误 |
| 清单检查器负例 | 分类漏项、伪 symbol、来源 SHA 漂移三类均明确拒绝；`inventory-negative-results.json` |
| 构建 | 正式 Native 包、正式 Web Trunk release 均 exit 0；`logs/native-final-package.log`、`logs/web-build-final.log`、`web-build-artifacts.json` |

静态校验命令：`cargo fmt --all -- --check`、`python3 scripts/check_docs.py`、`python3 scripts/workspace_dependencies.py --check`、`git diff --check`。清单另以两个正式运行时 JSON 执行 `scripts/check_large_document_inventory.py --runtime-schema … --runtime-ui-properties …`；没有用文本扫描冒充 Rust schema。

## 真实作者链路与保存根

固定目标是非 root UI 节点“课题”，及嵌入 Blueprint 的“画廊系数0确认”：`bpnode:01a15d3a-87fe-76b0-85a7-e78c1fdb585e`。从正式“视图 → 蓝图层级”将该节点拖入画布定位，在 50% 下拖动清晰标题栏；Native 64 屏幕像素、Web 32 CSS 像素均对应作者坐标 x 增加 64。

Native off/on 两例均实际完成：文本 ONE → 节点移动 → 文本 TWO → 移焦作者层级后 Project Undo 回 ONE → Redo 回 TWO → 显式保存 → 正常退出 → 独立进程冷开并读取 TWO。两例最终正式作者 document JSON 完全一致。字段仍有文本焦点时，既有 `edit.undo` 首先按文本范围路由；测试通过移焦层级明确选择 Project Undo。

Web 实际通过正式“导入项目 → 选择完整 .cell 目录”导入只读 QA 副本，完成上述代表操作、Undo/Redo 与显式保存。最初一次 typeText 后字段仅回显 `P` 并在 Enter 后提交；随后使用 paste 完整确认 ONE。此输入尝试保留在 trace，原因未定位，不归因产品或工具，也不与 Native 作为等样本性能比较。

保存判据包含正式 `HEAD → catalog → asset.current_revision → content CAS` 的 SHA/长度核验，并非只看任意 Content 文件。Native 另核对物理 Content 与作者根字节相等；Web 通过隔离 origin 的只读 IndexedDB/CAS 校验，读取前后 HEAD 一致。**Native off、Native on、Web 最终 content blob 完全相同**：

`fe000c1ac2b50eb5576a7660b9d25ca06c1a0ef5dfdb974829e5ab35bf875093`，2,173,823 字节；课题为 `P0-QA-TWO`，目标节点由 `[0,1800]` 到 `[64,1800]`，其余节点位置不变。

Web 随后 reload 为新 WebAssembly 页面，经“打开 Web 项目”正式重开；新页面仍为 TWO，且发布 HEAD/catalog/body 指针保持相同。此处是同一 Chrome 进程中的新 Wasm 页，不声称浏览器进程冷启动。证据：`native-on.saved-author-proof.json`、`native-on.author-compare.json`、`native-web-author-equivalence.json`、`web-saved-author-proof.json`、`web-cold-root-proof.json`。

代表截图：`native-{off,on}-blueprint-{before,after}.png`、`native-{off,on}-cold.png`、`web-blueprint-{before,after}.jpg`、`web-undo.jpg`、`web-cold.jpg`。`web-saved.jpg` 当帧仍在保存，保存通过由后续正式根与冷开证明支持。

## 观测基线与边界

Native on 有 222 条 stage records、3 条明确普通操作链路、3 个 CPU UI update-complete；Core/observer dropped 都为 0。Web 有 206 records、4 条链路/终点（含前述 P 输入）、Core/observer dropped 都为 0。Web 还实测 start/snapshot/stop/restart/snapshot：epoch 1→2，下一 UI tick 前 records/links/pending/drop/endpoints 即独立为空；停止后 `capture_active=false`。

| 实际链路 | Native dispatch→CPU update-complete | Web dispatch→CPU update-complete |
| --- | ---: | ---: |
| 属性 ONE | 613.315 ms | 464.9 ms |
| blueprint.node_move | 276.494 ms | 205.0 ms |
| 属性 TWO | 835.684 ms | 445.2 ms |

这些是少量代表样本。采样窗口有其它 Rust 构建与内存压力；Native envelope 保存 load average/250ms 主进程 RSS 采样，Web 没有完整全窗口 CPU 轨迹。没有据此承诺 p95、跨平台提速或 P1 的 50ms 目标。

| 累计数值事件 | Native | Web |
| --- | ---: | ---: |
| Accept attempts（含 Undo/Redo） | 5 | 6 |
| Recovery frame encode 逻辑字节 | 124,607,327 B | 138,432,232 B |
| 成功 Storage write 调用 payload | 39,574,385 B | 35,530,833 B |
| Document materialize | 1 次 / 2,177,260 B | 1 次 / 2,177,260 B |

两窗口操作数和保存时序不同；累计 payload 不是净新增磁盘、设备扇区 I/O 或峰值内存。嵌套/await wall stage 不相加冒充 CPU 时间。Core record cap 为 4096、observer cap 64、HostFrame cap 128；真实 HostFrame 明细发生覆盖（Native dropped 4749、Web 4536），其累计直方图/计数保留，不能称全帧明细完整。

终点是实际 CPU `ui_update_complete`。HostFrameStats 仅既有宿主计数与帧墙钟（cpu_frame_ms 名称不代表线程 CPU 时钟）；无作者 revision 呈现归因、GPU 执行时间、scanout 或听觉证明。课程运行与 Plot 曲线效果不属于本轮作者模式截图的通过项。未执行完整 workspace/all-targets、1000 操作或后续容量/迁移/GC 门。

原始失败均保留：暖缓存旧 graphics API 误命中、NO_COLOR 环境解析、源变更期间混合 Web 候选编译失败、测试 oracle/fixture 错误；最终构建及上述最终测试覆盖修正后的候选。早期 smoke 的微小缩放 drag 未改变作者坐标，已明确排除 Move 通过结论，最终 Move 以同 ID 正式保存根差量重验。
