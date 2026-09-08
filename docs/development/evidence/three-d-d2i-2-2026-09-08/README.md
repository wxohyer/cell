# D2i-2 稳定材质绑定格式与迁移

基线 `8a293d7` 加本批候选，分支 `codex/three-d-foundation`。
正式规范见 [Scene/Prefab v2](../../../../three_d/docs/material-bindings-v2.md)与
[Project 关系协议](../../../../project/docs/domain-relations.md)。

## 结果与范围

Scene/Prefab v2 使用完整稳定目标身份，区分继承、指定 Material 和明确无材质。
纯校验拒绝重复、局部错属、版本混用和无映射的旧覆盖迁移；关系校验读取保存 Definition、
Model 和精确 Material 版本，验证实体、组件及槽归属。引用枚举、语义 Diff、删除保护和
复制共同使用这些身份，Scene 与 Model 单独复制不会改变外部 Definition 的绑定目标。

默认仍创建 v1，空新字段不改变 v1 编码。显式迁移同时处理保存 baseline 和草稿，
保留原身份、备份及历史屏障；项目升至 epoch 5。新迁移意图使用 schema 3、
target_epoch=5，首条屏障 Journal 即为 5；恢复拒绝目标不一致和版本倒退。
新建普通项目仍为 epoch 4，实际用户项目未迁移，测试仅使用隔离夹具和临时目录。

当前投影对任意非空新绑定明确返回 Unsupported，避免在正式解析尚未接入时显示错误材质。
材质 Action、属性区、绑定解析及视觉验收留在 D2i-3/4。

## 验证

| 范围 | 最终结果 |
| --- | --- |
| 12 个受影响包及调用方，原生 all-targets | 547 通过，0 失败，1 忽略；72 个目标 |
| 全 workspace all-targets 编译 | 通过 |
| 12 个受影响包及调用方，wasm32 编译 | 通过 |
| 真实 Chrome 格式与投影 | 24 通过，0 失败 |
| 真实 Chrome / IndexedDB 断开重连 | 3 通过，0 失败 |
| 格式、文档、依赖政策、环境与空白检查 | 通过 |

唯一忽略项为 `native_import_graph_working_set_profile`，要求显式运行的既有导入内存测量，
本批未重跑该性能测量。桌面存储、新增绑定与版本回归均已计入 547 项，不重复相加。

本批最终整体结果见 [原生统计](native-summary.json)与[最终门禁](final-checks.json)。
原生受影响包及调用方运行记录见 [native.txt](native.txt)，全工作区 all-targets 编译见
[workspace-check.txt](workspace-check.txt)，相同受影响包的 wasm 编译见 [wasm.txt](wasm.txt)。
整体计数不重复加入针对性测试；全工作区编译不等同于全工作区测试。

- [格式与投影](format-projection.txt)：v1 固定字节、v2 往返、拒绝错误/重复目标、迁移身份
  保持以及非空绑定投影明确拒绝。
- [三维项目集成](bindings-project.txt)：两份正文、保存依赖、槽重排、无索引入边、错误
  entity/component/Model/slot、Material 种类与 pin 归属、复制、删除保护、Diff 和重开。
- [项目版本与恢复](epoch-tests.txt)：逐个持久写入边界注入故障，检查先前成功状态、确切
  恢复结果、首条屏障 Journal 和版本单调性；覆盖保存 v2/草稿 v1、Undo、加载历史 pin、
  raw content 精确版本与只需屏障而无需正文变换的迁移。
- [桌面存储](desktop.txt)：真实 DesktopFsStorage → ResourceRepository → DesktopProjectSession
  打开链；迁移后完全丢弃原会话，以只读和可写方式重开，验证编辑、Undo/Redo、保存以及
  epoch 5；只读阶段逐文件比较目录字节无变化。此项没有创建 GUI 窗口。
- [Chrome 格式与投影](browser-format.txt)：真实 Chrome 运行共享内核格式和投影测试。
- [Chrome / IndexedDB](browser-project.txt)：两份正文迁移、重复迁移无操作、Head 5 与
  intent 3；关闭测试数据库的全部捕获连接后创建只读会话，验证保存 revision 的父关系、
  baseline 与草稿。浏览器使用小型通用领域，三维 Adapter 的集成另由原生测试覆盖。

两个新增问题均先运行失败回归，再修复并运行通过：

| 问题 | 修复前 | 修复后 |
| --- | --- | --- |
| 8192 个共享绑定重复请求 16384 次，实际只有 4 个独立资源/版本要求 | [重复要求](budget-before.txt) | [完整身份去重](budget-after.txt) |
| 未启用关系扫描的领域遗漏 raw content 正文 epoch 检查 | [读取漏检](raw-epoch-before.txt) | [独立 epoch 钩子](raw-epoch-after.txt) |

旧客户端测试冻结基线 `8a293d7` 的 Head/intent/Journal 接受范围函数并加入旧版本通过的
正对照，确认新意图与首条屏障日志无法按旧范围接管；**没有运行旧客户端二进制**。
故障扫描使用内存故障存储，真实文件系统和 IndexedDB 重开是单独的运行证据。

关键命令（工作区根目录；依赖锁定）：

```bash
cargo test --locked -p cell_3d -p cell_3d_tools -p cell_project -p db -p scene_editor -p editor -p ui_editor -p eui_project -p cell_editor -p cell_scene_workbench -p cell_blueprint_workbench -p cell_ui_workbench --features cell_editor/scene-demo --all-targets
cargo check --locked --workspace --all-targets
cargo check --locked -p cell_3d -p cell_3d_tools -p cell_project -p db -p scene_editor -p editor -p ui_editor -p eui_project -p cell_editor -p cell_scene_workbench -p cell_blueprint_workbench -p cell_ui_workbench --features cell_editor/scene-demo --target wasm32-unknown-unknown
cargo test --locked -p cell_3d --target wasm32-unknown-unknown --test material_bindings --test projection -- --nocapture
cargo test --locked -p cell_project --target wasm32-unknown-unknown --test web_domain_relations -- --nocapture
python3 scripts/check_environment.py
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
python3 scripts/check_docs.py
git diff --check
```

浏览器 runner：Chrome 152.0.7977.76、ChromeDriver 152.0.7977.42、wasm-bindgen 0.2.128；
超时 120 秒，使用匹配的 CHROMEDRIVER / CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER。

## 限制

- 没有新增 GUI 或渲染验收；已有 Web 编辑器页面安全策略阻塞不记为解除，Windows 未运行。
- 完整候选仍保守扫描所有启用关系校验的活动根，依赖描述有累计预算，操作者需具备读取权限。
- MetadataOnly 打开先恢复通用状态，Adapter 注册后的文档读写才验证领域约束。
- LocalId 来源身份不复用仍是稳定绑定前提；任意来源重导入的身份保障留在 D5 正式入口。
- 不支持复制集合内 pinned Material 的 revision 重映射、嵌套 Prefab、skinned 覆盖或 PBR。
