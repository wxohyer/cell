# 应用组合根子系统规范（`app/*`）

> 顶层契约：[Cell 顶层架构契约](../docs/architecture/architecture-contract.md) · 触及交互路由与命令接线时必读 `.agents/rules/domain-input-command.md` · 制作或验收课件时必读 `.agents/rules/domain-courseware.md`。

## 1. 模块职责与依赖约束
- `app/cell_editor`（统一图形工作台）、`app/cell_editor_cli`（命令行与 Agent 入口）、`app/cell`（独立 `.cellapp` 运行器）是系统的**唯一组合根（Composition Root）**，负责平台生命周期、窗口/文件对话框 Host 适配及各正式模块装配。
- **架构禁区**：
  1. 任何正式模块严禁反向依赖 `app/*`；
  2. **组合根不是架构边界豁免区**：严禁把本应属于 `editor/*` 或 `project/` 的业务校验、持久化或 Undo 逻辑堆砌在 `app/cell_editor` 的 GUI 回调里，制造“仅 GUI 可执行的独占写入”；
  3. 窄输入适配器即便位于 `app/cell_editor` 内，也必须与业务 Controller 职责分离，只产出语义意图并走统一 `Project Command`。

## 2. 对外公开边界
- `app/cell_editor_cli` 的公开 CLI 命令参数与 JSON 输出协议
- 跨模块装配接缝：若在 `app/` 中发现缺少底层能力，应下沉到对应正式模块实现，不得在 `app/` 内用硬编码绕过 `ProjectSession`。

## 3. 模块内局部隔离准则
- 纯应用壳层装配（如菜单项绑定已有语义意图、窗口标题栏状态同步、macOS/Web 启动打包配置）只需在本目录与所调用的公开模块接口间核对，无需深入各底层模块内部实现。

## 4. 子系统局部验证命令
- CLI 装配与单测：`cargo test --locked -p cell_editor_cli`
- 编辑器编译与局部单测：`cargo check --locked -p cell_editor`（按需运行对应测试目标；GUI 交互改动须启动 `cargo run --locked -p cell_editor` 实测）
- 独立运行器：`cargo test --locked -p cell`
