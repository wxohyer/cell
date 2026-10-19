# M5B 正式路由、profile 与格式范围

> 2026-10-18 路径维护：共享函数执行实现已迁入 Player，源码链接转向当前同职责位置；本页历史基线和验收结论保持原记录。
状态：draft，`phase_commit: null`。完整 SHA256 与逐来源对比见 [source-identity.json](source-identity.json)。这里只核对 M5B route 与其已有支撑，不纳入 D4B Inspector、性能 probe、Project SavedOnly 实现或其它并行改动。原 full-run source record 保留其真实完整内容，其中附带的其它路径不变成本阶段修改清单。

## 正式菜单到已有文件保存器

| 入口/边界 | 实际源码 | 核对内容与已验证层级 |
| --- | --- | --- |
| File 菜单 | [cell_editor.eui.xml](../../../app/cell_editor/ui/cell_editor.eui.xml) | `file.export-saved-run` 子菜单含 `file.export-saved-native-run` / `file.export-saved-web-run`；源码核对 |
| 统一命令 | [command.rs](../../../app/cell_editor/src/command.rs) | 两个 enum、稳定 key、中文 label、菜单命令注册与 dispatch；有项目且无 pending operation/publication 时 enabled；不依赖当前活动作者 surface |
| UI 适配 | [ui.rs](../../../app/cell_editor/src/ui.rs) | 既有 package picker pending 时拒重复导出；空闲时取 Controller 包交 `package_picker.save`；区分取消、保存/下载请求和错误 |
| Controller 请求 | [run_release_export.rs](../../../app/cell_editor/src/project_controller/run_release_export.rs) | pending operation/publication/已有待交付包时拒；冻结原 Session、ProjectId、PR；调用真实 publisher 与正式 builtin Host specs；无 Save 重放 |
| Controller 回包 | [project_controller.rs](../../../app/cell_editor/src/project_controller.rs) | `SavedRunExported` 同时验证 ProjectId 与 Session pointer；旧来源不弹保存器；成功只将 cellpack 字节交已有 package_export，错误保留诊断 |
| 平台保存器复用 | [resource_package_picker.rs](../../../app/cell_editor/src/resource_package_picker.rs) | 原 Native `Resources.cellpack` 外部路径/原子落盘与 Web 下载；没有在本轮增加平台写旁路；源码存在不等于 GUI 文件验收 |
| 模块接线 | [lib.rs](../../../app/cell_editor/src/lib.rs)、[tests/mod.rs](../../../app/cell_editor/src/project_controller/tests/mod.rs) | run_release、Controller 子模块与真实回归接线均在 lib-test 构建中编译 |

[Controller 三项实际测试](../../../app/cell_editor/src/project_controller/tests/run_release_export_tests.rs) 从真实 authority 建 Scene、真实正文编辑、显式 Setup Save、再接受 dirty 正文。它们直接走正式 Controller API，验证两个 target、包 codec 与零 PR/history/cursor/author 变更，以及跨项目/同 ProjectId 新 Session 的旧回包拒绝。它们没有通过真实窗口菜单或 OS/browser 文件对话框。

## 静态完整核验与有限报告

[run_release.rs](../../../app/cell_editor/src/run_release.rs) 使用 `resolve_main(SavedPublished)`、正式 `prepare_run`、同 PR SavedOnly export。必需闭包与 codec 额外保存镜像都核完整确切文档、引用和 content/aux blob 库存；所有函数归档的所有模块、contracts、license 和 retained payload 都验证。不是只核编译所需模块或 package 名称。结束复核原 PR 与 author cursor，允许已存在 dirty 作者正文但不自动保存。

[run_release_tests.rs](../../../app/cell_editor/src/run_release_tests.rs) 七项包括真实 compiler/codec、缺失保存/陈旧 PR/取消、完整库存与修订拒绝、4 MiB 报告边界，以及真实冻结归档的 type-only / 不同 saved mirror / 额外 ZIP 损坏路径。真实包输入摘要见 [receipt](receipt.json)。

## 精确 product profile predicate

[application_runtime_host.rs](../../../app/cell_editor/src/application_runtime_host.rs) 提供组合根入口 `supports_function_release_profile`，直接委托 [function_tasks.rs](../../../player/src/application_runtime_host/function_tasks.rs) 的 `supports_release_profile`。代码对 `LibraryTarget::Native | LibraryTarget::Web` 使用 `matches!(profile, PROFILE | BUFFER_PROFILE | TYPED_PROFILE)`；静态 publisher 与实际 dispatch 都调用同一个函数。

[section.rs](../../../blueprint_function_wasm/src/section.rs) 的常量来自 [Definition 常量](../../../blueprint_definition/src/function_library.rs)：

| 精确 profile | Native 目标 | Web 目标 |
| --- | --- | --- |
| `cell.scalar.v1` | 接受 | 接受 |
| `cell.buffer.v1` | 接受 | 接受 |
| `cell.typed.v1` | 接受 | 接受 |
| 其它字符串 | 拒绝 | 拒绝 |

这是静态适配器注册条件，不产生执行 grant。实际 dispatch 另核 ABI=1、实际 section 与冻结 binding profile 一致、module digest 与 entry key 等完整身份。静态 publisher 两个 target 的 Native 测试也不证明 Web 进程已执行。

## 格式机器登记

[format-baseline-registry.json](../../../docs/architecture/format-baseline-registry.json) 中，`cell.run_release_report` 的 schema_version 为 1，owner/type 是 `run_release.rs::RunReleaseReport`；显式 String `schema_id` 对应 `RELEASE_REPORT_SCHEMA`，`schema_version` 对应 `RELEASE_REPORT_VERSION`。codec_sources 同一 owner，decode_policy 明确 bounded encode-only、exact saved closure、无作者或执行权威。strict-reader 条目明确不含 grants、secrets、engine/worker state；序列化审计登记 `json` 的两次 `serde_json::to_writer_pretty`。

报告先验证 schema/header，再以不分配输出的 writer 数完整 JSON，超过 4 MiB 或整数溢出即拒；之后 exact capacity 编码。交付数据继续是现有 `.cellpack` / CELLPKB1/schema 1，报告为派生诊断。当前 GUI route 只交 cellpack 字节，不能据内部 report.json 通过宣称 report 下载或独立离线发行完成。

[格式首次拒绝](format-first-unregistered.txt)、[显式 identity 类型拒绝](format-second-header-type.txt) 与 [最终登记门通过](format-final.txt) 均来自原运行日志；本次整理未运行格式门或 Cargo。
