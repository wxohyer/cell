# Cell 最高工作宪法（联邦总纲）

> 公理全文见[最高架构宪法](docs/architecture/constitution.md)；专项细则见 `.agents/rules/`（按需触发，平时不读）；旧契约归档于[历史索引](docs/history/README.md)。

## 一、最小知情权与海关豁免令（省 Token 铁律）
- **起点**：检查 `git status` 与分支，保留已有修改与未跟踪文件。
- **直达**：按下方路由**只读目标州的 `AGENTS.md` 与目标源码**；Cargo manifest 与源码是当前事实。
- **海关豁免**：未改该州对外海关接口签名、未新增跨 crate 依赖边、未改持久格式版本时，属【州内自治】——**禁跨州搜全库调用方、禁读外州文档、只跑本包单测**（`cargo test --locked -p <pkg>`）。
- **跨州通关**：触碰海关接口、依赖边或持久格式时，必读对应 `.agents/rules/` 领域法，同步更新 `scripts/workspace-policy.json` 或[格式基线](docs/architecture/format-baseline.md)，并测调用方。

## 二、七大联邦辖区路由

| 辖区 | 地域法 | 管辖范围 |
| --- | --- | --- |
| 项目与存储 | [project/AGENTS.md](project/AGENTS.md) | `project/`、`db/`、`storage/`、`resources/` |
| 蓝图与运行 | [blueprint/AGENTS.md](blueprint/AGENTS.md) | `blueprint*`、`runtime/`、`player/`、`publish/`、`release/` |
| 编辑与宿主 | [editor/AGENTS.md](editor/AGENTS.md) | `editor/*`（含 `host`、`protocol`）、`scene_editor/` |
| 前端工作台 | [frontend/AGENTS.md](frontend/AGENTS.md) | `frontend/*`（`asset_preview`、蓝图/UI/场景前端） |
| 交互与控件 | [eui/AGENTS.md](eui/AGENTS.md) | `eui*`、`input/`、`graphics/`、`icons/` |
| 三维与渲染 | [render/AGENTS.md](render/AGENTS.md) | `render/`、`three_d*`、`fire/`、`fluid/`、`animation/` |
| 应用组合根 | [app/AGENTS.md](app/AGENTS.md) | `app/*`；正式模块禁依赖 `app/arena/examples` |

原语铁律：`cell_id` 零内部依赖；`cell_permission` / `cell_semantics` 仅依赖 `cell_id`；`math` / `cell_core` 禁依赖 UI/渲染/应用；共享代码兼容 Desktop 与 `wasm32`。

## 三、八条宪法底线
1. **输入与草稿**：设备事件止步于 Input / 窄适配器，编辑器只收语义意图；连续交互只改 Draft，确认一次 Command / Transaction，取消零历史（禁每帧提交再 `merge_key` 合并）。
2. **唯一权威**：`ProjectSession` 是唯一作品事实来源；一切修改走统一 `Project Command`，GUI / CLI / Agent 对等且无窗口可测；视图与缓存不作第二权威。
3. **内存四态**：严分 `Draft` / `Accepted` / `RecoverySynced` / `Saved`；内存驱动界面，禁写后默认完整回读；持久失败不回滚作品，`Unknown` 先核实不盲重试。
4. **类型解耦**：存储、预算、增量、历史、恢复与 GC 禁按节点名或函数库写特判；属性扩展走单一描述符与通用 Patch，防跨层连坐。
5. **课件分离**：**课件逻辑必须 100% 通过蓝图完成，严禁硬编码或为单个课件修改引擎**；通用能力缺口独立立项交付。
6. **身份与预算**：校验完整身份与基线（退休 ID 不复用，禁刷最新基线绕过冲突）；执行边界验权；解析、求值、队列与 Wasm 沙箱均有硬预算。
7. **同构恢复**：提交前与冷重开校验相同不变量；恢复不跳坏帧，GC 遇未知 schema 或未证实读者覆盖一律阻断删除。
8. **先证后修**：查崩溃先拿日志/堆栈/复现；文档与代码冲突时记录影响，不按旧 API 建平行实现。

## 四、Agent 科层制与机器执法
- **分层协作**：主代理任调度官（定辖区、划文件所有权、复核证据，不盲读全库）；独立检索、单州实现与只读审计委派子代理（局部任务优先轻量模型），返回路径、基线、结论与未验项。
- **机器门禁**：构建加 `--locked`，第三方版本集中于 `workspace.dependencies`。
  - 文档/格式：`python3 scripts/check_docs.py`、`git diff --check`（改格式加跑 `python3 scripts/check_format_baseline.py`）。
  - 依赖/代码：`python3 scripts/workspace_dependencies.py --check`、`cargo fmt --check` + 受影响包测试（Web 加 `wasm32` 检查；GUI 跑实际应用）。
- **交付**：中文提交说明，单一可回退边界；分别报告编译、测试、运行、视觉与限制。
