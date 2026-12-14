# Cell 对 Skrifa 0.44.0 的窄补丁

## 上游与许可

- 版本：`skrifa 0.44.0`，来自 [crates.io 固定版本](https://crates.io/crates/skrifa/0.44.0)。
- 上游仓库：[googlefonts/fontations](https://github.com/googlefonts/fontations)。
- 原 `.crate` SHA-256：`819ab7d62b1d3e72d9d9dea5650bac30424f9111364bb94928dbf5ecad1baa68`。
- 原始许可保持 [MIT](LICENSE-MIT)／[Apache-2.0](LICENSE-APACHE) 双许可。
- 归档与全部源文件原始／当前摘要位于本任务生成物根 `f2/skrifa-compatibility/`。
  Cargo manifest、原 Cargo.lock、generated 与 scripts 均保持原版。

## 补丁范围

`src/outline/glyf/hint/error.rs` 增加两个分类查询。原有 `HintError::is_invalid_cvt_index()`
识别 `InvalidCvtIndex`，QA-13 增加的 `HintError::is_execution_budget_exceeded()` 识别
`ExceededExecutionBudget`。unit 回归区分两种错误与点索引、截断指令及栈错误。
原库的 VM、scaler、hinting 规则、循环预算和其它错误传播均未修改。

README 原许可证 badge 指向不存在的本地 anchor，改为实际许可证链接；本文件是 Cell
新增的来源、理由和移除说明。没有修改其它上游源码。

## 使用理由与边界

EUI 完整 Showcase 在内置 Inter Regular 的 `↺`（glyph 1882、face 0、26 ppem）上遇到
严格 hint 的 `InvalidCvtIndex`。同字体 SHA 与参数下，独立 FreeType 2.14.3 DEFAULT
outline 加载成功、PEDANTIC 返回 0x86 Invalid_Reference，其它测试字号及 `A` 对照成功。
这不证明轮廓损坏，不能直接把正常 UI 的整候选拒绝。

QA-13 中，内置 JetBrains Mono 的 `→`、`≠` 等符号在严格 hint 的 `LOOPCALL` 上触及执行上限。
EUI 检查错误类型、操作码、字形上下文和编译期等宽字体来源。只有满足这些条件的执行超限
和原 CVT 兼容错误可在 VM 终止后对同 glyph／face／ppem／variation 重画一次无指令轮廓。
测量和 paint 共用同一准备入口并单列次数。其它执行超限和来源、结构、轮廓、资源预算失败
仍由原 Host 整候选门处理。分类不读取错误字符串，也不启用 non-pedantic 模式。

## 验证与移除

候选的实际执行状态见[字体重构实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/font-memory-refactor-progress.md)。
上游发布包的完整 cfg(test) 引用了未随包提供的 `font_test_data` 支持，本目录 manifest
加原锁文件的 unit 构建因此失败，原始日志在 F2 生成物中保留，未向生产依赖补入测试包。
分类可另由最小隔离 harness 直接 include 精确补丁源与真实 read-fonts 类型验证，仅提供
不参与分类的 Program 枚举上下文；该结果不等同完整 Skrifa 测试或 VM 验证。
EUI 的真实 Inter 26px、A→↺→A 状态隔离、
其它字号、坏 glyf、预算、原 Showcase 交互及 Native／Web 画质属于独立门，方法存在不等于
这些门已通过。此补丁不建立进程硬内存或任意输入硬实时保证。

上游提供等价稳定错误分类 API 后，移除本地 path patch，并用同一来源、预算与画质回归验证；
不得以升级依赖顺带替换本轮锁定版本。若上游改动了 hint 行为，重新冻结相应兼容判据，
保留既有 F0／F1 原始证据。
