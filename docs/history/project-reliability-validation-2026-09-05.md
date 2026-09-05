# Project reliability 实施与验收记录

日期：2026-09-05。工作分支：`codex/project-reliability-hardening`。

这是实施证据快照，不是发布批准。代码已分批本地提交，尚未推送或创建 PR；Windows 实机门禁
尚未运行，不能把本记录解读为原计划全部阶段已验收。

## 已实施的可靠性边界

| 范围 | 实现与回归覆盖 |
| --- | --- |
| 异步任务 | Native 单 Worker；factory/Future unwind 转失败；spawn/send 失败释放门禁；poison 恢复；事件消费前保持顺序 |
| 完成副作用 | Cut Paste 仅在 Applied 后清理对应 generation 的剪贴板；失败和过期剪贴板结果不清理新状态 |
| 目标身份 | Controller 保留 source/entry 类型；不存在、非目录、跨 source 目标拒绝执行，不回退根目录 |
| 用户状态 | 按 project/key 串行合并；150 ms debounce；有界 flush；错误可观察；Native Provider panic 可恢复；Web 共用顺序语义 |
| Storage | 进程 nonce + 全局 sequence + create_new 重试；失败清理自有临时文件；Provider 复用 Storage |
| Lease v2 | 三态进程探测；进程启动身份；系统释放的回收协调锁；完整 owner 记录原子发布；实际 heartbeat worker 与健康状态 |
| 只读与错误 | AccessMode/条目状态双层 capability；只读跳过写 Adapter；Rejected/Unsupported 不改变项目健康状态 |
| 创建项目 | staging 内完整初始化与验证；最终路径无覆盖发布；并发创建和故障注入覆盖 |
| Browser | 目录范围查询；稳定 key 比较并选择性重建；Asset View 可见范围绘制；键盘选择滚动；模块拆分与 Intent/Reducer |
| 文档与 CI | 当前事实与历史计划分离；实际 manifest 依赖图生成和分层检查；Native/wasm/Windows/Chrome CI 与定时性能任务 |

任务顺序采用“一个 pending 操作，完成事件消费后才可派发下一个操作”的契约，项目切换也受同一
门禁约束；没有另加可并行执行的 operation/session generation 队列。剪贴板拥有自己的 generation。

## 自动化证据

本机 macOS Native：

- `cargo test -p cell_storage -p cell_project -p db`：通过。Project 共 70 个 Native 测试，Storage 15 个，db 26 个。
- `cargo test -p cell_editor -p eui_components --lib`：通过，Editor 43 个、组件 146 个，包含新增 Intent/Reducer 测试。
- `cargo clippy -p cell_editor -p cell_project -p cell_storage -p eui_components --all-targets --no-deps -- -D warnings`：可靠性集通过；后续 Browser 拆分曾报告多余 return，已修正并复验。
- `cargo clippy -p cell_editor -p eui_components --all-targets --no-deps -- -D warnings`：最终 Browser/Controller 收尾改动通过。
- `cargo build -p cell_editor --bin cell_editor_desktop`：通过。
- `cargo check -p cell_editor --target wasm32-unknown-unknown`：通过，覆盖其共享依赖。
- `cargo fmt --all -- --check`、文档检查、依赖图一致性检查和 `git diff --check`：通过。

真实 Chrome wasm 测试页面：

- `web_storage`：4 个通过（IndexedDB CRUD、原子替换、二进制等现有合同）。
- `web_session`：1 个通过。
- `web_user_state_writer`：1 个通过；连续状态更新合并、flush 后读回最新 generation、后续写入顺序。
- 测试使用与 lockfile 匹配的 wasm-bindgen 0.2.126 runner。交互服务器在页面报告通过后关闭，
  不把主动关闭服务器产生的进程退出状态当成测试结果。

Windows：

- 已加入 Windows CI 和真实子进程崩溃恢复测试。
- 本地 GNU Windows 交叉检查在 `ring` 的 C 编译阶段被缺少 `x86_64-w64-mingw32-gcc` 阻断。
- 尚无 Windows 编译成功或测试通过的证据。CI 文件存在不等于 CI 已运行。

没有声称执行并通过整个 workspace 的所有应用、示例与 benchmark 测试。

## 实际运行与交互证据

Native 使用独立临时 QA app bundle 与临时项目，未修改用户已有项目：

- 正常启动、首帧呈现、原生创建项目对话框、创建项目和创建 Blueprint 成功。
- Native GUI 自动化坐标操作未可靠触发所有按钮，因此没有将 Native 剪切粘贴、两个实例只读浏览
  标为人工交互通过；相应 Controller/Session 自动化测试另列。

Web 实际编辑器（本机服务）：

- 创建项目、从文件菜单创建 Blueprint 成功。
- 选择资源 → 编辑菜单剪切 → 切换 UI 目录 → 编辑菜单粘贴，显示 `粘贴移动 · Revision 2`。
- 资源出现在 UI 目录，再次打开编辑菜单时 Paste 灰置，确认跨异步完成后剪贴板已清理。
- Tiles/List 切换、项目面板最大化与还原呈现正常。
- 页面重载后重开项目的 GUI 验收未完成：浏览器控制连接失效。状态恢复已有自动化测试，不能
  替代这条未完成的 GUI 检查。

## 首次 release 性能基线

本机 Criterion，sample-size 10、warm-up 0.2 s、measurement 0.5 s。下表为估计中心值，
不是 UI 帧耗时；模型构造 benchmark 的输入 clone 位于 setup，导航/重命名包含被测 Browser 的析构。

| 场景 | 中心值 |
| --- | ---: |
| 10k 平铺资源，初始完整模型 | 30.507 ms |
| 10k 资源 / 1k 文件夹，初始完整模型 | 24.546 ms |
| 100k 资源 / 1k 文件夹，初始完整模型 | 202.22 ms |
| 10k 模型目录导航 | 7.1648 ms |
| 10k 模型单资源改名更新 | 18.017 ms |

这是首次 release 基线；不使用此前 debug 结果计算优化百分比。100k 完整模型仍有明显一次性构造成本，
不能据此声称达到 60 fps 或远程大项目性能目标。正常两列 Browser 路径只投影当前目录资源与目录骨架。

## 尚未关闭的验收项与实现边界

1. Windows 原生 CI、崩溃恢复和 Storage 合同需在 Windows runner 执行。
2. Native 双实例只读、GUI 重开恢复、大目录滚动/HiDPI/缩小窗口的完整交互矩阵尚未跑齐。
3. 增量能力目前是目录范围 snapshot + 稳定 key 比较 + 选择性视图重建；尚无端到端分页查询、
   ProjectDiff 订阅传输或只修改单个 Tree 节点的协议。不能把原计划中这些中期优化标为 Implemented。
4. 已有模型级基准与可见项范围回归，但还没有逐帧 allocation/render 分解或固定 CI 性能回归阈值。
5. Web 正常项目切换可以 await flush；浏览器强制关页/进程被杀无法保证最后一次异步 IndexedDB 写完成。
6. Lease v1/弱身份及未知进程状态保守 Busy；共享文件系统须支持 hard link 和 OS 文件锁。Windows
   目录刷盘不具有 Unix 目录 fsync 的相同保证，文档明确区分。

现有用户改动 `docs/architecture/overview.md`、`.github/copilot-instructions.md` 和
`.github/instructions/` 保留，不纳入本次提交。

本次临时 Native QA 应用和本机 Web / wasm 测试服务器已结束；临时 QA 项目保留，未删除用户数据。
