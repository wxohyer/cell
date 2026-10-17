# M1A 函数库作者流程验收

2026-10-13，`codex/blueprint-function-library`，基线 `175f41bc`。
本记录随 M1A 补齐提交保存；源码、构建和原始日志摘要见[验收收据](receipt.json)。
完整日志、截图、QA 项目、构建缓存与验收应用位于
`/Volumes/App/codex/cell/blueprint-function-library/m1a/`（以下称 Q）。

## 交付范围

内置六个 compute Function 共用正式目录、作者 Command 和冻结运行目录。
本阶段完成节点创建、输入及独立属性覆盖、声明约束、Reset、连线、撤销/重做、
复制依赖、保存重开、Native/Web GUI 和无窗口作者入口。
当前作者格式仍为统一版本 1；片段的 `library_imports` 是当前完整载荷的必填字段，
不提供缺字段载荷迁移。外部 WASM Task、项目导入和发行属于后续 M2/M2A/M5。
生产 Query/Effect 的对象绑定随后续 Host/类型阶段接入，不以字符串或 Self 伪装为 Handle。

## 实际 GUI 与执行

两端均通过真实鼠标、键盘和正式菜单创建项目、蓝图和节点，没有直接生成作者 JSON。
先创建并撤销/重做 `lerp`，在 Inspector 确认 `a=10, b=20, t=0.25`，
手动连接 `Event BeginPlay → Print String` 和 `lerp.result → In String`。
随后创建浮点常量 4，并手动连接到 `lerp.a`。

| 场景 | Native | Web |
| --- | --- | --- |
| 节点库搜索、点击/拖放创建及创建 Undo/Redo | 通过 | 通过 |
| 输入覆盖，Enter 确认；未确认输入 Escape 取消 | 通过 | 通过 |
| 无输入连线的插值运行 | `12.5` | `12.5` |
| Reset t 后运行，撤销 Reset 恢复 0.25 | `15`，已恢复 | `15`，已恢复 |
| 常量 4 连接 a，原 fallback 10 保留且标记已连线 | `8` | `8` |
| 撤销这根连接；随后重做 | `12.5`，连接已恢复 | `12.5`，连接已恢复 |
| concat 独立 separator 属性，left=Hello、right=Cell、separator=" / " | `Hello / Cell` | `Hello / Cell` |
| 保存后关闭原进程/页面，用新进程/页面打开原项目并运行 | 通过 | 通过 |

Native 项目是 Q 下 `NativeFunctionLibraryQA.cell`，Bundle ID 为
`dev.cell.blueprint-function-library-m1a`。最终新进程读取的完整 `document.query` 结果，
与关闭前逐值完全相等，包括节点、Pin、连接、导入、布局、属性、Revision 和 clean 状态；
见[冷重开证明](native-cold-reopen-proof.json)。完整原始查询为
Q 下 `native-final-before.json` 与 `native-final-reopen.json`。
四节点插值图另做了一次相同检查及冷重开运行 8，随后五节点图再次重开运行拼接结果。

Web 在 `http://127.0.0.1:18084/` 的独立项目 `W` 中验收，ProjectId 记录于收据。
原页面关闭后新建页面，从 IndexedDB 项目列表选择原项目，确认五个节点、三条连接、
两种函数字段与布局，并重新执行得到 `Hello / Cell`。
Web 重开是新页面和新 WASM 实例，不宣称重启了整个 Chrome 进程。

![Native 冷重开后的字段、连线与真实输出](native-final.png)

![Web 冷重开后的字段、连线与真实输出](web-final.png)

## 自动化与无窗口回归

全部 Cargo 构建/测试使用锁定工具链、`--locked --offline` 和任务专用缓存。
仅为共享作者回归增加 wasm 目标 dev-dependency，复用已有 `wasm-bindgen-test 0.3.78`；
Cargo.lock 只增加 `blueprint_editor` 的测试依赖边，没有升级版本。

| 验证 | 结果与原始记录 |
| --- | --- |
| `cargo test -p blueprint_editor` | 214 项通过；Q/`editor-frontend-tests.log` 的全部 Editor 测试段 |
| `cargo test -p blueprint_editor_frontend --lib` | 237 通过、2 跳过；Q/`frontend-lib-final.log` |
| `cargo test -p cell_editor --lib blueprint` | 128 通过、7 跳过；Q/`app-blueprint-tests.log` |
| 标准库真实算法及目录/运行一致性 | 3 项通过；Q/`standard-library-tests.log` |
| 同一作者测试 `--target wasm32-unknown-unknown --test library_author_commands` | Chrome headless 3 项通过；Q/`web-author-command-tests.log` |
| 最终 App wasm 构建 | `trunk build --locked --offline` 通过；Q/`web-final-build.log` |
| Native desktop/bridge 构建与签名应用打包 | 通过；Q/`native-build.log`、Q/`package-final.log` |
| 环境/LFS、文档、格式登记、依赖政策、fmt、diff | 通过；Q 内对应检查日志 |

Editor/Frontend 合并运行日志尾部保留了修复前的一项 Frontend 失败；
全 Frontend 最终成功结果以上表单独日志为准，不将该旧失败标为通过。
既有显式跳过的 GPU/人工用例没有被伪称为自动化通过；本记录单列实际应用的视觉验收。

作者回归使用 GUI 规划器同一 `BlueprintAuthorPlan` 与正式 Adapter，覆盖完整创建 Diff、
外来作用域和陈旧 Revision 拒绝、导入复用与精确实现冲突、完整/稀疏修改等价、
正反 delta、丢弃候选、Reset、错误类型和外来字段拒绝、复制依赖与新作者 Pin 身份。
应用回归进一步经 ProjectSession 的 Undo/Redo、保存、重新打开及真实 ApplicationRuntimeHost 执行。

稀疏覆盖测试确认 warm prepare/undo/redo 保持同一个 `Arc<Base>`，
完整正文 encode/decode 计数为 `(0, 0)`，并拒绝 delta 重绑函数身份。
确认投影严格比较变化数量、唯一性和每条变化，使用与正式 delta 相同的属性字节表示，
拒绝伪造、缺失和重复回执。此结论针对领域增量路径，不推导为整个 GUI 零克隆；
既有应用元数据投影的 `Arc::make_mut` 克隆成本没有在大库场景测量。

真实 Input 回归覆盖 Escape 不改正文/dirty/Revision/cursor/History、取消后的迟到失焦不提交，
以及下一次正常编辑失焦恰好提交一次。拒绝或校验失败后保留原编辑租约，
第二次 Enter 不会静默切到新 Revision。引用字段在缺目录的只读投影下仍拒绝 UUID 文本。

## 限制和观察

Native 运行记录出现独立声音设备的 buffer underrun/overrun 信息；函数输出与作者事务通过，
本阶段未将声音设备验收纳入范围。Web 采用当前 Chrome，不覆盖其它浏览器和离线发行。
本阶段没有外部 guest 执行、外部包导入、Bytes 或复合库类型交付；这些仍按后续里程碑实施。
