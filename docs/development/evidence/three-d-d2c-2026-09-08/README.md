# D2c Prefab 生成与来源升级验证

基线 `f7f86ae`。本批将静态导入生成的单根 Prefab 加入同一次 Project 候选图，保留正式
Scene/Prefab v1；新增 sidecar schema 2 与 `gltf.static.v2` recipe。升级规则见
[转换合同](../../../../three_d_tools/docs/static-gltf.md)。

| 检查 | 结果与日志 |
| --- | --- |
| 工具单元与材质 | [tools-lib-material](tools-lib-material.txt)：10 + 6 项通过 |
| 静态转换工具 | [static-tools](static-tools.txt)：26 项通过 |
| Prefab 与记录 | [core](core.txt)：5 Prefab + 16 ImportRecord 项通过 |
| Scene 与项目闭环 | [scene](scene.txt)：4 单元 + 9 既有会话 + 6 快照 + 6 导入，共 25 项通过 |
| 应用组合 | [app-registry](app-registry.txt)、[app-readonly](app-readonly.txt)：2 项通过 |
| 真实 Chrome | [browser](browser.txt)：16 记录 + 5 Prefab + 6 材质 + 26 静态转换，共 53 项通过 |
| 原生调用方 | [callers](callers.txt)：cell_editor / Scene Workbench 编译通过 |
| Web 调用方 | [wasm](wasm.txt)：scene_editor / cell_editor / Scene Workbench 编译通过 |
| 环境与门禁 | [environment](environment.txt)、[checks](checks.txt) |

合计 90 个原生、53 个真实 Chrome 用例通过。原生工具首轮有一个
[预算断言失败](initial-tools.txt)：来源对象预算早于身份预算触发。测试增加未使用材质后，
10 个来源对象可通过，而原 13 个身份到新增 Prefab 后 14 个身份准确触发指定边界；
没有放宽错误匹配或生产预算。初期草稿调用不匹配的[编译错误](initial-prefab-compile.txt)
也保留，后续改用规范构造与固定命名空间组件身份并通过固定字节回归。

```bash
cargo test --locked -p cell_3d_tools --lib --test static_import --test material_import
cargo test --locked -p cell_3d_tools --test static_import
cargo test --locked -p cell_3d --test prefab_import --test import_record
cargo test --locked -p scene_editor --lib --test static_gltf_import --test resource_snapshot --test project_session
cargo test --locked -p cell_editor --lib unified_controller_fills_partial_registry_idempotently_on_one_session
cargo test --locked -p cell_editor --lib managed_readonly_session_registers_query_adapters
cargo test --locked -p cell_3d -p cell_3d_tools --target wasm32-unknown-unknown --test prefab_import --test import_record --test static_import --test material_import
cargo check --locked -p cell_editor -p cell_scene_workbench
cargo check --locked -p scene_editor -p cell_editor -p cell_scene_workbench --target wasm32-unknown-unknown
```

原生使用临时 runner 复制并逐字节校验 Cargo 构建的测试二进制后执行，减少外置卷启动延迟；
Chrome 使用 wasm-bindgen-test-runner 0.2.128 和匹配驱动，只开放本机回环测试端口。
Cargo.lock 与第三方版本没有修改。

真实临时项目验证一次发布四种资产、Prefab 的真实 Model 引用与空材质列表、生成来源与旧
scene 来源分离、留存 sidecar 重组与 recipe 全表一致、所有 baseline 真实 pinned；
双实例得到 4 draws / 1 unique Primitive，作者字节不变，Undo/Redo/只读重开保持结果。
缺 Prefab Adapter、错误 kind/辅助 Blob/缺失/额外/pinned binding 均拒绝；失败不发布部分图。
多 Scene 切换保持各自生成身份；v1 精确升级保留全部旧 ID，v2 重放不分配新 ID。

两个组合根的注册已更新，文件选择和场景放置 UI、正式 GPU Viewport 继续后续阶段。
本批没有新三维视觉验收；CPU draws/Primitive 计数不是 GPU draw-call/上传证据。Windows 未运行。
