# 面板无效刷新修复与验收（2026-10-17）

修复前基线为 `9fed1ae1444fe6134f720d8269b372e046367616`。本轮不修改作品格式、
Project Command、Draft 确认、Undo 或保存权威；展示缓存仅负责保留式控件投影。

## 修复边界

- 折叠 SideBar View、隐藏 SideBarHost／FloatingToolPanel／Visibility 正文退出活动树；
  完整子树保留控件身份、取消旧捕获与 FocusOut 的路径。Hidden 仍保留布局占位。
- EditToolbar、FloatingToolPanel、Visibility 不再把子内容 Paint 升级为 Layout；
  Collapse 相同展开集合不重新布局，Retainer 的 clip／刷新模式变化只请求 Paint。
- Retainer 在隐藏／裁剪期间清理帧状态时保留未绘制的缓存更新，重显后退休旧 checkpoint，
  不以持续 Layout 或 `needs_frame` 保持缓存债务。
- 输出状态观察使用只读访问；隐藏调试面板继续维护运行／权限／断点／回执，延后控件投影，
  显式打开先显示并同步当前模型。相同调试模型复用控件。
- Scene 显示与播放控件按可见分栏投影，实际可安装的选择／规范化数值相同时不访问可变控件。
  特别覆盖禁用的“自定义”预设，避免反复尝试选中不可选项。
- UI 属性表单比较完整展示快照；自有动作、回执和取消使缓存失效。Pending 保留原 reducer，
  稳定 Rejected 保留候选与诊断；选择往返仍恢复标题句柄。配方表单逐控件比较再写。
- 完整 App 更新链路同时收拢屏幕消息区域、界面测试层几何／输入围栏、停止的蓝图惯性、
  运行诊断、标题工具条、层级菜单以及文档 reflow 的同值可变访问。

## 同输入对比

相同确定性探针，各稳定观察 8 帧；本机锁定依赖的 Debug／test 构建。毫秒数是
指定同步入口加 `UiScene.update` 的局部 CPU 时间，不包含渲染器准备或 GPU，不能当作整机 FPS。
完整数字及原始日志 SHA-256 见 [comparison.json](comparison.json)。

| 场景 | 修复前 | 修复后 |
| --- | --- | --- |
| UI 相同快照的布局次数 | 8 | 0 |
| 配方相同快照的布局次数 | 8 | 0 |
| Collapse 相同 keys 的布局次数 | 8 | 0 |
| 三种包装层内纯 Paint 的布局次数／次变化 | 1 | 0 |
| 折叠侧栏内持续刷新控件的活跃帧／网格变化 | 8/8，8/8 | 0/8，0/8 |
| Visibility Hidden 内持续刷新控件的活跃帧 | 8/8 | 0/8 |
| 隐藏输出同步的网格变化；CPU 中位数 | 8/8；0.078 ms | 0/8；0.008 ms |
| 1 个隐藏 Scene 显示同步的网格变化；CPU 中位数 | 8/8；2.916 ms | 0/8；0.005 ms |
| 3 个隐藏 Scene 显示同步的网格变化；CPU 中位数 | 8/8；3.319 ms | 0/8；0.006 ms |
| 已挂载隐藏调试面板、无运行任务；CPU 中位数 | 8/8 网格变化；4.086 ms | 0/8 网格变化；0.011 ms |

短时采样会受构建／测试负载影响，失效次数比微秒级差异更有确定性。
`mesh_changed` 不等于整份数据重复上传 GPU：Native Renderer 仍可在 CPU 编译、图片批次准备
和数据比较后跳过实际 buffer 上传；本轮消除了这些重复准备的入口。
Retainer 策略分级最后补入，旧 after 探针中的 `retainer_clip=Layout` 不代表最终状态；
最终以 `paint_policy_changes_refresh_mesh_without_layout_and_preserve_frame_modes` 回归为准。

## 自动验证

- 环境与实体化 LFS 检查、文档、依赖边界、格式、`diff --check`。
- 8 个共享／前端包完整 `--lib` 测试：1654 通过、22 忽略。包包括 eui、eui_components、
  editor_ui_shared、blueprint_editor_frontend、ui_editor_frontend、asset_preview、
  scene_editor_frontend、eui_winit。忽略项含显式真实 GPU／手工环境入口，不计为通过。
- App 初轮选定 136 项：121 通过、12 失败、3 忽略；保留原始日志。
  修正调试显式打开、禁用预设同值比较及分栏回归定位错误后，失败项逐项闭环。
  并行 fixture 的 Busy／自动发布时序失败独立重跑通过，没有为此修改生产会话或放宽原断言。
- 跟进一轮：Blueprint frontend 11 通过，App 25 通过、1 个自定义预设遗漏失败；
  最后修正禁用选项比较后，App 7 通过、Scene display 4 通过，含完整空工作区、
  Blueprint→Scene→Blueprint 空更新、多分栏 resize／激活与隐藏 Scene 同步。
- Retainer 先用同输入复现隐藏后旧 glyph 缓存，再验证 Hidden／Collapsed、折叠侧栏和
  viewport culling 后新 glyph、尺寸及 ID 保留；隐藏待更新状态不产生持续动画或布局。
- `cargo check --locked -p cell_editor --target wasm32-unknown-unknown` 通过。
- `cargo check --locked -p cell_editor --features pathtrace` 通过。

原始生成物统一位于本机 `/Volumes/App/codex/cell-panel-refresh-fix`；早期定向日志在
`/Volumes/App/codex/cell-panel-refresh-audit`，两者均不属于作者项目或版本控制的源码。

## Native 运行

使用独立的 `PanelRefreshQA.cell` 副本，保留原 RecentMenuQA 工程。通过正式 Project Command
在副本创建 Scene、UI、Blueprint、RenderRecipe，并在 GUI 创建按钮。

Debug 构建已验证：材质自动完成预览及往返切换、长表单滚动和纹理下拉菜单、数值草稿取消、
UI 选择／Slot 选项／名称草稿取消、配方来源菜单及滚动、调试面板显式打开／隐藏／恢复、
空输出面板，以及 Scene 自定义曝光 1.5 和显示设置折叠／恢复。
Scene、自定义曝光、无运行任务的调试面板和空输出同时可见，在无额外输入／查询的 4 秒窗口内
记录 0 次 `update_ui`、0 次 `present`。

补充 Release 观察：使用保留原 Browser 行为的 `8cde8622` 优化包，在同项目副本执行 6 次
材质属性上下滚动，共 12 个 UI 更新帧、7 个网格变化帧，布局次数为 0；变化帧 UI 总耗时
中位数 9.252 ms，最大 86.210 ms（首帧）。短窗口包含首次绘制、并行编译和系统调度，
因此不把中位数解释为固定 FPS，也不隐去首帧高值。后续 Project Browser 的专门修复与最终
Native 比较见[资源浏览器滚动记录](../project-browser-scroll-2026-10-17/README.md)。
Debug 首次表单布局与冷资源准备不作为稳定帧耗时，也不把操作回执完成时间当作材质真正渲染时间。

`RUST_LOG=cell_host_trace=debug` 可复核 App 总 CPU 时间、UiFrame 阶段耗时、布局次数、
基础网格复用、真实上传字节及提交。阶段数据不包含 GPU 执行时间。
本轮实际交互验收为 macOS Native；Web 做了 wasm 编译检查，没有宣称浏览器交互或光追出图验收。
