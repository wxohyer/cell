# Cell Editor 补全施工 P0：当前基线与状态所有权

基线 `main@8559525f`，开始时工作区干净。继续以**当前程序真实渲染结果**为
外观基准；旧设计图与早期 M0 图只用于比较历史变化。本阶段改正工作区导航并保存
重构前可复跑的截图，没有修改作者数据或应用行为。

| 领域 | 本次当前源码/Metal 夹具 1600×1000 图 | 功能检查来源与边界 |
| --- | --- | --- |
| Blueprint | [当前 Workbench](evidence/cell-editor-modularization-p0-2026-09-26/blueprint-current.png) | 真实 ProjectSession、6 节点/5 连接与选中 Branch；本次只验证渲染及 GPU，不证明当前 Web/macOS 鼠标/触控板/保存 |
| UI | [当前 Workbench](evidence/cell-editor-modularization-p0-2026-09-26/ui-current.png)、[选中 Button 的 Inspector](evidence/cell-editor-modularization-p0-2026-09-26/ui-inspector-current.png) | 真实 UI 文档与 Slot 属性；本次只验证离屏绘制及 GPU，未触发属性编辑 |
| Scene | [当前 Workbench](evidence/cell-editor-modularization-p0-2026-09-26/scene-current.png) | Scene 编辑器、两材质测试模型、Gizmo/工具区；本次只验证离屏绘制及 GPU，未测动画和真实窗口输入 |

截图由当前 `cell_editor` 的两个显式 ignored GPU 测试产生：

```bash
cargo test --locked -p cell_editor --lib ui::visual_regression::capture_full_cell_editor_blueprint_gpu -- --ignored --nocapture --exact --test-threads=1
cargo test --locked -p cell_editor --lib ui::visual_regression::capture_scene_viewport_environment_gpu -- --ignored --nocapture --exact --test-threads=1
```

Apple M4/Metal 的两项测试均通过 `GPU validation`。默认受限执行环境没有可用
Metal adapter，首次 Blueprint 测试以 `NotFound/no_adapter_backends: METAL` 退出；
在设备可用的执行环境按完全相同命令重跑通过。两项测试均为离屏、无窗口与无持久
用户项目写入。图片转码为 PNG 只供评审，原 RGBA/PPM 输出位于本机 `/tmp`。

`python3 scripts/check_environment.py` 通过：Rust/Cargo 1.90.0、锁定 workspace、
wasm 目标和受跟踪 LFS 实物均有效。此前[全工作区测试与 Web 手工记录](cell-editor-modularization-m7-2026-09-25.md)
属于旧提交，不能当作本次基线 HEAD 的完整 Native/Web 验收。当前真实窗口输入、
Inspector IME/焦点、保存关闭重开、资源冷/热及 P95/P99 仍需逐阶段验证。

## 源码和状态归属基线

| 当前入口 | 当前责任 | 应保留的所有者/下一步 |
| --- | --- | --- |
| `app/cell_editor/src/project_controller.rs`、`project_controller/*` | 一个 Session、Command/读取任务结果，也混合 Blueprint/UI/Scene 状态与预览策略 | Session、授权、单写者及迟到回执保留 Host/Project；领域意图和纯命令规划逐域迁出 |
| `app/cell_editor/src/editor_documents.rs` | 文档 Tab 与四类 `Surface`，亦同步各域视图 | Host 保留 Tab/Grid，前端贡献文档视图生命周期、Inspector provider 与窄意图接口 |
| `app/cell_editor/src/scene_ui.rs`、`hierarchy_views.rs` | Scene Inspector 与三个层级的领域展示/动作 | 领域状态归各前端，共用树机制归共享 UI；只有活动 ToolView 的投影回绑留 Host |
| `frontend/shared/src/lib.rs` | 静态 `TemplateInstance` 能构建并保留命令/绑定元数据，但尚未生产挂载三前端 | P1 从当前 EUI Builder 补作用域、主题、卸载与多 Tab 合同；不建第二 UI 运行时 |
| `frontend/blueprint`、`frontend/ui`、`frontend/scene` | 画布与多个操作已迁入；Blueprint/UI Inspector 模板仅是自定义叶；Scene 固定 Inspector 是 XML | 按 P2–P5 逐域完成界面模板和所有权纵切，普通字段不能隐藏在万能叶中 |
| `frontend/resource_browser`、`frontend/asset_preview`、`editor/resources`、`render` | 已有 Browser、预览与共享缓存/设备池 | P6–P7 收完缩略图/读取策略、Worker、精确失效和多消费者压力门禁，不另建池 |

`app/cell_editor/src` 当前有 72 个 Rust 文件、约 50,057 行（包含大量测试）；该数
只作为规模观察，不是成功阈值。进展以 app 中的领域职责和旧入口消除、前端生产
模板真实使用、功能/资源/性能门禁为准。每个文档实例与公共侧栏根分别拥有身份；
作品正文、Revision、Undo 和发布仍只有 ProjectSession 权威。

下一阶段在此基线上建设 P1 的静态模板挂载与 Scene 首个生产消费者。本阶段记录的
Native/Web 及性能未验项不会因完成 P1 自动变为通过。
