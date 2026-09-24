# D2g 正式编辑器场景接入证据

基线 `b7bd2e1` 加本批候选。详细契约见
[场景编辑](../../../../editor/scene/docs/scene-editing.md)与
[正式 Cell Editor](../../../../app/cell_editor/README.md)。

## 本批结果

- 共享有界自包含 GLB 导入和显式目标编辑通过同一 ProjectSession；独立工作台复用导入入口。
- 正式 Cell Editor 组合 Scene 层级、位置输入、基础颜色视口、文件选择和显式 Prefab 放置。
  异步完成绑定 Project/Scene/代次，已发布修改必须消费；输入绑定所见实体与快照，整次 XYZ 手势
  只提交一次。失败不切换到其它 Scene、不把旧输入写到新选择。
- GPU 失败保留旧图，取消坐标草稿并停用场景编辑；当前有效 Scene 实际编码成功才恢复。
  此失败门控由 UI/真实 Session 回归模拟验证，本批未主动制造真实 GPU 内存耗尽。
- Web 只读 prepare/apply/execute 统一返回 ReadOnly；真实跨 Principal 拒绝仍返回 PermissionDenied。
- 可选 `scene-demo` 使用正式 Provider 新建、导入、两次实例化和保存；已有工程不被覆盖或替换。

## 自动化与编译

| 范围 | 已执行结果 | 原始证据 |
| --- | --- | --- |
| scene_editor 原生全包 | 52 项通过 | [领域回归](scene-tests.txt) |
| Cell Editor 原生 | 56 项通过；后补 demo 启动采用/防替换 1 项通过，共 57 唯一项 | [正式应用](editor-final.txt)、[启动接入](demo-adoption.txt) |
| Scene Workbench 原生 | 12 项通过 | [应用调用方](app-tests-before-gpu-guard.txt) |
| 真实 Chrome Project | 14 项通过 | [会话/授权/资源图](web-write-access.txt) |
| 真实 Chrome Scene | 3 项通过 | [导入/编辑/历史/只读重开](browser-scene.txt) |
| 原生应用构建 | 通过 | [构建](build-native.txt) |
| 正式应用 scene-demo wasm 编译 | 通过 | [wasm](wasm.txt) |
| 锁定依赖、LFS 大小与摘要 | 通过 | [环境](environment.json) |

原生共 121 个唯一用例；[5 项场景 UI](scene-ui-tests.txt)和
[2 项 Demo](demo-tests.txt)已包括在 Cell Editor 中，不能重复相加。
未计入之前 D2e 的 GPU 像素回读；本批 Chrome 测试使用真实 IndexedDB/OPFS 会话，但没有 EUI Canvas。

关键命令：

```bash
cargo test --locked -p scene_editor
cargo test --locked -p cell_editor --features scene-demo --lib
cargo test --locked -p cell_editor --features scene-demo --lib demo_startup
cargo test --locked -p cell_editor -p cell_scene_workbench --lib
cargo test --locked -p cell_project --target wasm32-unknown-unknown --test web_write_access --test web_session --test web_author_read --test web_import_graph -- --nocapture
cargo test --locked -p scene_editor --target wasm32-unknown-unknown --test web_editing -- --nocapture
cargo check --locked -p cell_editor --features scene-demo --target wasm32-unknown-unknown
```

Web test runner 使用锁定的 wasm-bindgen 0.2.128 和本机匹配的 ChromeDriver；本批锁文件仅添加
应用/测试依赖边，没有升级第三方版本。

初次真实 Chrome 发现只读错误码不一致，保留[原错误](initial-browser-readonly-error.txt)，修复后严格
ReadOnly 断言通过。尝试 `cell_project --lib` 的 wasm 测试暴露既有 Native pollster 测试未隔离，
保留[原编译错误](initial-web-lib-test-error.txt)；本批改用公开端口的独立 Web 集成测试，没有新增 pollster。
早期 UI 提前 render 导致 3 项 Browser 聚焦回归，移除提前 render 后通过；
[原错误](initial-browser-focus-regression.txt)与最终应用日志分开保存。
Demo 测试曾误用投影字段名，修正为正式 draws 字段后通过，保留[原错误](initial-demo-test-field-error.txt)。

## 实际运行与限制

原生正式 Cell Editor 实际呈现两个双色立方体；左实例 X 从 -1.7 全选替换到 -3，Undo 恢复
-1.7 且随后失焦没有回写旧草稿；Redo 恢复 -3。Y 改为 1.25 后画面上移，保存状态正确。
左键旋转与滚轮缩放有实际画面反馈；[保存的作者文档](native-saved-scene.json)记录左实例
`[-3, 1.25, 0]`、右实例 `[1.7, 0, 0]`。路径、二进制摘要和验收范围见[运行记录](runtime.json)。

首个可写验收窗口随后出现手动修改，保留其状态；该二进制早于最后的 GPU 失败门控。
随后用包含该门控的新构建在独立只读窗口重开同一工程，通过 Browser 选择 Main.scene 并 Enter：
两个模型可见，左实例仍为 `[-3, 1.25, 0]`，坐标和全部写按钮禁用。此时会话也读取到后续
手动修改的持久草稿，因此状态为未保存；不能把它描述为关闭全部写会话后的干净重开。
只读窗口已正常关闭，可写窗口保留。原生文件对话框、右键平移、最小窗口和关闭全部写会话后的
完整保存重开仍需单独补验。

Web Trunk 构建通过，本机回环服务 HTTP 200。浏览器工具访问页面时无法核验管理员安全策略，
拒绝导航；因此不标记 Web Canvas 首帧、页面导入或编辑交互通过。
首次 Trunk 启动不接受环境 `NO_COLOR=1`，改成支持的 `NO_COLOR=true` 后启动，
保留[原错误](initial-trunk-env-error.txt)。Windows 未运行。

稳定材质绑定、正式 Browser 指针拖入与完整 GUI 门禁尚未完成，D2 整体仍未退出；
本批不宣称 PBR 光照、精确鼠标落点或特效系统已经实现。
