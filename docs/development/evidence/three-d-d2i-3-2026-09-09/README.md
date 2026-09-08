# D2i-3 材质快照、正式编辑与属性区

基线 `2ccfaf9` 加本批候选，分支 `codex/three-d-foundation`。
规范见 [Scene/Prefab v2](../../../../three_d/docs/material-bindings-v2.md)、
[编辑入口](../../../../scene_editor/docs/scene-editing.md)与
[属性区设计](../../../../design/products/cell-editor-family/screens/scene-material-bindings-v1.md)。

## 结果与边界

投影按 Model 默认 → Renderer / Definition 覆盖 → Scene 实例覆盖解析，区分缺少记录与
显式无材质。所有绑定验证完整目标，包含 inactive 与未被 Primitive 使用的 slot。
覆盖在实例范围解析，Model 缓存与 PrimitiveKey 不因材质改变；快照加载覆盖 Material 的
精确版本，并对几何块继续授权、验证与 Arc 复用。

正式 `scene.material_binding_set` / `prefab.material_binding_set` 沿已有 Project 权限、
Revision、候选关系、事务与历史。Scene helper 对相同 Material/None 消除无操作；原始
SemanticAction 仍按独立事务处理，没有覆盖时移除记录明确拒绝。

Cell Editor 沿现有深色 Inspector 增加槽位、三态材质、固定版本与来源。v1 明确启用后
使用正式 MigrateDomains，保留保存/草稿备份并归档旧历史；不自动升级真实项目。
列表按完整快照身份缓存，按实体累计限制 1024 个 slot、2048 个已保存 Material；
旧菜单代次、旧帧、换对象、只读、忙碌和失败预览不能写入新目标。忙碌后保留原槽选择。

## 验证

| 层级 | 结果 |
| --- | --- |
| cell_3d 全部目标 | 84 通过 |
| scene_editor 全部目标 | 71 通过 |
| cell_editor 全部目标，含 scene-demo | 69 通过 |
| cell_scene_workbench 全部目标 | 12 通过 |
| 真实 Metal GPU 既有像素回归 | 5 通过 |
| 原生测试合计 | 241 通过，0 失败，0 忽略 |
| 真实 Chrome 新增材质投影 | 7 通过 |
| 编辑器/Workbench/领域/渲染 Web 编译 | 通过 |
| 当前原生编辑器构建 | 通过 |

统计见 [summary.json](summary.json)。[core.txt](core.txt)、[scene.txt](scene.txt)、
[editor.txt](editor.txt)、[workbench.txt](workbench.txt)、[gpu.txt](gpu.txt) 是各自完整日志。
[浏览器回归](browser-projection.txt)、[Web 编译](wasm.txt)、
[原生构建](native-build.txt) 分开保留。只计最终整包结果，不再次累加针对性测试。

新增 7 项投影测试同一输入先 [全部失败](projection-before.txt)，再
[全部通过](projection-after.txt)。新增 8 项正式编辑集成覆盖：显式迁移、保存 Definition
继承、三态与 pin、错属及缺失目标、伪造 SemanticRef、错误参数、单实例隔离、Undo/Redo、
保存与只读重开、删除保护、隐藏/未使用槽位、预算和几何块 Arc 复用。
应用新增 3 项 UI 事务回归及 1 项 Controller 回归，覆盖旧实体/槽/选项代次拒绝、
忙碌后仍选原槽、预览/只读保护和固定材质保存重开。

整包首轮失败见 [scene-before.txt](scene-before.txt)：v1→v2 新增 affordance 改变节点
metadata，完整语义 Diff 正确输出 NodeUpdated；旧测试只接受 PropertyChanged。
更新断言后仍验证完整 old/new 材质记录与 affordance 差异，最终 71 项全部通过。

## 运行、视觉与平台限制

当前构建在正常桌面权限下启动，并创建
`/private/tmp/CellSceneDemoD2i3.cell`：保存 Scene v1、2 个作者实例，见
[native-runtime.json](native-runtime.json)。示例由既有正式 demo 入口创建；原生 Controller
测试另验证两个实例共享 Model、4 个 draw 与 2 个 primitive。应用仍打开供后续验收。

首次受限启动在 macOS RegisterApplication 阶段 SIGABRT，摘要见
[native-startup-sandbox.json](native-startup-sandbox.json)。GUI 控制连接返回
`Computer Use server error -10005: timeoutReached`，因此本批**没有实际鼠标材质切换或
视觉验收截图**，不将进程启动、保存示例或 UI 队列测试冒充人工交互通过。
PNG 是开发前生成的设计参考，不是运行截图。

浏览器测试首轮无法监听本机测试端口，见 [browser-sandbox.txt](browser-sandbox.txt)；
正常权限后 7 项通过。GPU 首轮受限环境没有 Metal adapter，见
[gpu-sandbox.txt](gpu-sandbox.txt)；正常桌面权限后 5 项通过。这两类环境限制未通过修改
测试断言或改成忽略来规避。实际 Web 编辑器页面未重做验收，既有页面阻塞没有宣称解除。

D2i-4 继续实际 Desktop/Web 材质切换、完整视觉和共享资源上传计量。
本批只证明快照中几何块复用；既有 GPU 测试通过不等于新增材质切换零几何上传专项已验收。
尚未运行 Windows、完整 PBR 或 Material 参数编辑。现有 Select 可搜索，但全部匹配项弹层
没有独立滚动虚拟列表；大规模列表可用性不由本批双材质示例证明。

## 命令与静态检查

```bash
cargo test --locked -p cell_3d --all-targets
cargo test --locked -p scene_editor --all-targets
cargo test --locked -p cell_editor --features scene-demo --all-targets
cargo test --locked -p cell_scene_workbench --all-targets
cargo test --locked -p render --test static_scene_gpu
cargo test --locked -p cell_3d --target wasm32-unknown-unknown --test material_binding_projection -- --nocapture
cargo check --locked -p cell_editor -p cell_scene_workbench -p scene_editor -p render --target wasm32-unknown-unknown --features cell_editor/scene-demo
cargo build --locked -p cell_editor --features scene-demo
cargo fmt --all -- --check
python3 scripts/check_environment.py
python3 scripts/check_docs.py
python3 scripts/workspace_dependencies.py --check
git diff --check
```

Chrome runner 使用既有 Chrome 152 / ChromeDriver 152 与 wasm-bindgen 0.2.128，超时 120 秒。
环境与静态检查分别见 [environment.json](environment.json)、[fmt.txt](fmt.txt)、
[docs.txt](docs.txt) 与 [dependencies.txt](dependencies.txt)。未运行全 workspace 测试；
本批未改变依赖边、工具链或锁定第三方版本。
