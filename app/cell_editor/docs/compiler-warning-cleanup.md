# Native 编辑器编译警告清理

2026-10-21，针对默认 Native `cell_editor` 构建清理 Rust 源码警告，基线为
`79c5e016`，使用仓库锁定的 Rust 工具链和 `--locked`。

## 修改范围

- 删除未使用导入、私有函数和重复状态字段；导入操作仍由原有 `apply_operation` 字段关联。
- 将只供测试使用的适配器和入口限定为 `cfg(test)`，正式运行继续使用 Player 与项目会话的已有入口。
- Web 下载代码按 `wasm32` 编译；Native 继续通过输出位置选择与正式发布交付路径工作。
  删除无调用方的旧 Native 保存分支，保留原子写入回归，并验证正式选择器取消路径。
- 将弃用的原子 `fetch_update` 改为 `try_update`，保持闭包和内存序不变；
  收紧内部 Blueprint Plan 入口可见性，清理多余括号。

没有增加全局 `allow(warnings)`，没有升级工具链或依赖，也没有修改项目作品数据。

## 验证结果和边界

- Native `cargo check --locked -p cell_editor`：Rust 警告从 35 条降为 0，检查成功。
- Native `cargo build --locked -p cell_editor --bin cell_editor_desktop`：构建成功，
  Rust 源码警告为 0；仍有一条 Apple `ld` 调试链接提示：`__eh_frame` 超过 16 MB，
  无法完整编码 compact unwind 偏移，可能影响异常展开性能。本次未抑制该提示，
  未改变 panic、异常展开或构建配置。
- 相关 Editor 回归共 69 项通过，4 项原有 ignored；Blueprint library sync 回归 5 项通过。
  Native helper 相关测试使用 `scripts/run_editor_native_tests.py` 的签名、固定 hash 和暂存流程。
  首次直接运行的 helper manifest 配置失败保留在日志中，正式流程下相关 6 项全部通过。
- wasm32 编辑器检查成功，仍有 32 条平台分支警告；测试配置也有既有警告。
  以上均不计入默认 Native 生产源码的 35 条基线，不宣称全工作区或所有配置零警告。
- 本次没有界面行为变更；已有运行窗口的 Output 为 0 行，未将此视为新构建的运行验收。
  两个二次函数项目的验证成功，不涉及作者数据写入。

测试与界面检查由 GPT-6.1 sol low 执行。日志、诊断清单及汇总位于本机
`/Volumes/App/codex/cell-plot/editor-warnings/`，主要入口为 `validation-summary.json`、
`rust-warning-inventory.json`、`after-native-diagnostics.json` 和
`final-native-build-diagnostics.json`。这些是本机生成物，不属于可移植的仓库测试输入。
