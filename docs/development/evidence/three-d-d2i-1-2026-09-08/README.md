# D2i-1 通用项目关系校验

基线 `1d09510` 加本批候选，分支 `codex/three-d-foundation`。
正式入口见[领域协议](../../../../project/docs/domain-relations.md)；
后续范围见[稳定材质绑定方案](../../three-d-material-bindings-plan.md)。

## 结果与范围

领域 Adapter 可声明有预算的描述依赖，Project 统一检查权限、资源种类、完整 revision
归属和字节完整性。依赖使用保存版本或精确 pin；保存 baseline 与不同的作者正文均校验。
完整候选扫描覆盖未修改引用方、缺少引用索引以及联合导入的新对象。

准备、应用、历史、Checkpoint、导入、外部修改、迁移及读取均接入；发布和恢复继续验证
读取过的描述对象。含关系证据的迁移意图使用 schema 2，使旧恢复器拒绝忽略新守护。
未启用 Adapter 不开启关系扫描；通用 Project 未增加三维、UI 或渲染依赖。

三维 Adapter 尚未启用本协议，没有开放 Scene/Prefab v2、项目写入 epoch 或材质绑定 UI，
没有迁移实际用户项目。本批测试使用独立的小型成员引用领域。

## 验证

| 范围 | 结果 | 原始记录 |
| --- | --- | --- |
| 10 个受影响包及调用方，原生 all-targets | 407 通过，0 失败，1 忽略 | [原生测试](native.txt) |
| 同一组包，wasm32 检查 | 通过 | [wasm 编译](wasm.txt) |
| 真实 Chrome / IndexedDB | 2 通过，0 失败 | [浏览器测试](browser.txt) |
| 领域关系集成的针对性运行 | 15 通过 | [集成回归](relations-focused.txt) |
| 发布中故障的针对性运行 | 1 通过 | [发布回归](publication-focused.txt) |

共 **407 项原生测试通过**。唯一忽略项是显式运行的原生导入 working-set 测量，
本批未重跑该性能测量；不是失败。按测试目标拆分的计数见[统计](native-summary.json)。
针对性运行已包含在原生整体计数中，不重复相加。新增协议单元测试覆盖身份/种类/pin、
摘要/长度、权限、多跳/无进展/循环及各累计预算；集成测试覆盖依赖草稿不替代保存版本、
保存 baseline 不能被修好的草稿掩盖、无索引入边、候选图顺序、复制、Undo/Redo dry-run、
作者读取/语义查询/只读重开、ImportFiles、外部修改和三类领域迁移。

发布故障回归在内容安装阶段破坏未修改依赖的 CAS：应用失败后内存、历史与旧 Head 不推进；
描述仍损坏时恢复拒绝。只修复破坏的对象后，重开继续日志中的确切操作并成功读取。
迁移回归还检查失败前无 intent、schema 2 守护、重复迁移无操作、历史屏障与只读重开。

Web 测试使用真正的 `WebStorage` / IndexedDB。关闭该测试数据库所有捕获连接后，
创建新只读会话，验证保存依赖语义及失败后 baseline/draft、Head/revision 保持不变。
工具版本：Chrome 152.0.7977.76，ChromeDriver 152.0.7977.42，wasm-bindgen runner 0.2.128。

关键命令（均从工作区根目录执行）：

```bash
cargo test --locked -p cell_project -p db -p scene_editor -p editor -p ui_editor -p eui_project -p cell_editor -p cell_scene_workbench -p cell_blueprint_workbench -p cell_ui_workbench --features cell_editor/scene-demo --all-targets
cargo check --locked -p cell_project -p db -p scene_editor -p editor -p ui_editor -p eui_project -p cell_editor -p cell_scene_workbench -p cell_blueprint_workbench -p cell_ui_workbench --features cell_editor/scene-demo --target wasm32-unknown-unknown
# CHROMEDRIVER 和 CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER 指向上述匹配工具，超时 120 秒。
cargo test --locked -p cell_project --target wasm32-unknown-unknown --test web_domain_relations -- --nocapture
python3 scripts/check_environment.py
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
python3 scripts/check_docs.py
git diff --check
```

这次运行覆盖所列 10 个包的 all-targets，不是全 workspace 测试。无第三方版本、锁文件或
工具链变更。格式、文档、依赖政策与环境结果见[最终门禁](final-checks.json)。

## 限制

- 写入保守扫描所有启用关系校验的活动领域根，操作者必须有相应 `asset.view` 权限；
  分区授权或大项目优化需后续完善的入边索引，当前不能跳过未知引用方。
- MetadataOnly 项目打开先恢复通用状态，Adapter 注册后的文档读取才执行领域关系验证。
  无关系证据的旧迁移流程仍使用 schema 1；新作者格式还需独立的项目写入 epoch 屏障。
- 本批新增的是存储/领域自动化运行，没有新增 Mac 窗口、GPU、Web 编辑器页面或视觉验收。
  先前 Web 页面安全策略阻塞仍不记为通过；Windows 未运行。
