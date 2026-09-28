# 编辑能力与 AI 接入实施记录

日期：2026-09-28。范围及退出条件见[已批准实施计划](editor-authoring-ai-access-implementation-plan-2026-09-28.md)。
用户授权逐阶段实施、验证并提交；提交说明使用中文。E5 保持排除。

## 基线与工作区

- 起点：`interractive@ef8f438c`。
- 开始时唯一未提交文件为实施计划的最终补充，纳入本次已批准范围。
- 前序 TitleBar、画幅和图标修改已提交，继续保留；用户作品 `wcr.cell` 不作为写入测试 fixture。
- Rust 1.90.0，Cargo.lock v4；验证使用锁定依赖，构建前环境检查。

## 阶段状态

| 阶段 | 状态 | 当前证据与下一步 |
| --- | --- | --- |
| 0 基线与复现 | 基线完成，复现继续收敛 | E1 隔离项目回归已失败复现；E2 / E6 分别由相应阶段诊断，不预写根因。 |
| 1 保存与连续提交 | 保存已完成自动验证，字段修复进行中 | Project 原子 SaveAll、Host 项目级路由与检查点独立入口通过；Native / Web 总体验收仍待阶段 8。 |
| 2 启动 / 命中 / AX | 待实施 | 当前只进行无用户作品写入的复现诊断。 |
| 3 类型化属性 | 待实施 | 与 EUI 构造、领域校验、Inspector 一致映射。 |
| 4 密码基础 | 待实施 | 真实输入与遮罩投影、语义保护。 |
| 5 视觉字段 | 待实施 | 常用样式、覆盖 / 重置、有限真实字重。 |
| 6 AI 接入 | 待实施 | 同一会话的本机端点、授权查询、准备 / 应用、回执、CLI / MCP。 |
| 7 预览观察与代理 | 待实施 | 来源、generation、坐标映射与基础动作。 |
| 8 总验收 | 待实施 | 默认 / feature、Native / Web、真实 AI 连接与保存重开分别验证。 |

## 阶段 0 证据

- `python3 scripts/check_environment.py` 通过，LFS failures 为空；原始报告 `/tmp/cell-ai-stage0-environment.json`。
- `python3 scripts/workspace_dependencies.py --check` 通过。
- `python3 scripts/check_docs.py` 通过，开始时 364 个 Markdown 文件。
- `cargo fmt --all -- --check` 报告未修改的 `app/cell_editor/src/ui/visual_regression.rs` 两处既有格式差异；
  原始日志 `/tmp/cell-ai-stage0-fmt.log`。修改文件另做格式检查，不混入无关格式修正。
- 保存缺陷复现：`cargo test --locked --offline -p cell_editor --lib save_project_publishes_ui_after_its_document_is_closed_and_reopens_clean -- --test-threads=1`。
  失败断言为“project save must publish dirty UI working copies”，0 通过、1 失败；
  日志 `/tmp/cell-ai-stage0-save-repro.log`。同一用例将在阶段 1 修复后转绿，随修复一起提交。
- 当前没有以此宣布 Native / Web / AI 接入验收通过。

## 提交与验收记录

### 阶段 0 基线提交

- `b96ef8a8`：文档：记录编辑能力与 AI 接入实施基线。

### 阶段 1a：原子项目保存

- 生产正式 SaveAll 冻结全部 dirty WorkingCopy，构造同一候选 / 正反 Diff，一次发布 Head。
  权限、引用、依赖、关系与发布失败沿原 ProjectSession / Adapter / 恢复合同验证。
- 项目菜单与 Cmd/Ctrl+S 复用该入口；增加独立“创建检查点”。无 dirty 时不推进版本或历史。
- feature 项目保存直接从同一会话取 published revision / EditCursor，不依赖活动编辑器种类；
  支持已关闭三域文档以及尚无新 accepted edit 的生产 dirty 副本。
- 原阶段 0 失败用例转绿。实际三个领域 Adapter 的关闭文档、一次版本发布、保存并新 Controller 重开验证通过。
- `cell_project` 默认全包 235 通过、1 ignored；feature 全包 247 通过、1 ignored。
  初次 loopback bind 受环境 PermissionDenied 限制，单例另行运行已通过；结果分开记录。
  新 SaveAll 回归 8 项通过，包括逐持久边界故障恢复、权限、批次关系、完整依赖 Diff 和 Undo/Redo 重开。
- 应用保存专项默认 / feature 各 4 项通过；命令注册 8 项、菜单 3 项通过；
  既有三域 feature SaveAll 回归 1 项通过。
- Project 默认 / feature 及应用默认 wasm32 检查通过；修改文件 fmt、docs 与 diff 门禁收尾复核。
- 日志：`/tmp/cell-project-save-all-{full,feature-full,loopback,wasm,feature-wasm}.log`、
  `/tmp/cell-ai-stage1-{save,feature-save,command,menus,feature-mixed,wasm}.log`。
- 这些结果证明自动与无窗口集成范围；当前没有宣称真实 Native / Web 操作或 MCP 接通通过。
