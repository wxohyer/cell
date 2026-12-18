# 基础交互与控件子系统规范（`eui*` · `input/` · `graphics/` · `icons/`）

> 顶层契约：[Cell 顶层架构契约](../docs/architecture/architecture-contract.md) · 触及焦点环/IME/嵌套 UI 租约时必读 `.agents/rules/domain-input-command.md`。

## 1. 模块职责与依赖约束
- `input` 负责设备事件归一化、Binding / Context / Trigger 与帧时序，不依赖 EUI、渲染或领域业务。
- `cell_graphics` 与 `cell_icons` 负责 CPU 二维矢量/Mesh、SVG 光栅化与稳定图标目录，不持有 GPU 生命周期或文件/网络 I/O。
- `eui`、`eui_declarative`、`eui_font` 提供通用基础 Widget、布局、样式与通用焦点/命中路由；`eui_components` 提供纯 ViewModel 驱动的复合控件；`eui_winit` 负责桌面窗口与 `InputFrame` 宿主桥接。
- **架构禁区**：通用控件库**严禁写入具体业务领域逻辑（禁止依赖蓝图节点、三维场景实体或项目事务）**；`TextInput` 的局部输入缓冲撤销不得冒充已接受作品的 Undo 栈。

## 2. 对外公开边界（触碰须执行跨模块验证）
- `input/src/lib.rs`、`eui/src/lib.rs`、`eui_components/src/lib.rs`、`eui_winit/src/lib.rs`
- `graphics/src/lib.rs`、`icons/src/lib.rs`（已发布图标稳定 key 不得随意破坏）

## 3. 模块内局部隔离准则
- 单个 Widget 的排版测量、绘制图元生成、字体字形缓存或纯控件动画调整，只要不改公开 Widget API 与输入帧协议，只需在本包与 `examples/eui` 内自检，无需扫描 `editor/` 或 `project/`。
- 首次构建涉及字体/图标资源时先确认 `python3 scripts/check_environment.py`（LFS 资源已实体化）。

## 4. 子系统局部验证命令
- `cargo test --locked -p input -p cell_graphics -p cell_icons --lib`
- `cargo test --locked -p eui -p eui_components --lib`
