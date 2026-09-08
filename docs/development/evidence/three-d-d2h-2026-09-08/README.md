# D2h 正式资源浏览器拖入场景

基线 `b3be155` 加本批候选。入口见[正式编辑器](../../../../app/cell_editor/README.md)
和[共享组件](../../../../eui_components/README.md)。

## 行为与边界

- Browser 的 Tiles、List、全文件 Tree 接入真实指针拖动，复用旧 Explorer 的捕获、阈值、
  取消、预览与有界完成队列。目录内拖放仍为资源移动/复制；外部目标由应用显式授权。
- 正式 Cell Editor 从按下的完整资源身份放置单个 Prefab，默认世界原点，一次 ProjectSession
  修改和一次 Undo。释放时重验项目、Scene、代次、作者/项目版本、可写状态和当前可见范围。
- 页面已经布局后切换目录，会为新模型重新注册场景目标。只读、忙碌、旧场景、GPU 预览错误、
  Browser 最大化和过期目标不会误写。布局变化取消尚未完成的手势，稳定后新拖动可继续。
- Tree 的点击/展开草稿在父控件接管拖动后清理；取消后的按下序列消费到释放，不变成一次点击。
  新手势被队列预算拒绝时不丢弃此前已经完成的意图。
- 外部目标和结果坐标与 Browser 自身布局坐标相同。正式 Workbench 没有外层滚动变换；
  其它宿主若将 Browser 嵌在外层平移/滚动中，须自行转换目标坐标，本批不宣称自动转换。

## 自动化与构建

| 范围 | 结果 | 原始记录 |
| --- | --- | --- |
| eui_components 全部 lib 测试 | 192 通过 | [整合测试](native-tests.txt) |
| 正式 Cell Editor，含 scene-demo | 65 通过 | [整合测试](native-tests.txt) |
| 独立 Scene Workbench | 12 通过 | [整合测试](native-tests.txt) |
| EUI Tree 原有回归 | 12 通过 | [Tree 测试](tree-tests.txt) |
| Mac 应用构建 | 通过 | [构建](native-build.txt) |
| 正式应用与独立工作台 wasm 检查 | 通过 | [wasm](wasm.txt) |
| LFS、锁定依赖、环境 | 通过 | [环境](environment.json) |

共 **281 项唯一原生测试**。针对性的 [57 项组件](component-focused.txt)和
[8 项应用拖放](app-drop-focused.txt)已包含在上述全量结果中，不重复相加。
实际 UiRuntime 输入覆盖 A 已选中时拖动 B、一次放置、捕获释放、Undo/Redo、保存重开、
资源路径不变，以及过期/只读/隐藏目标拒绝。该输入链测试不等同于 OS 窗口或 GPU 验收。

关键命令：

```bash
cargo test --locked -p eui_components -p cell_editor -p cell_scene_workbench --features cell_editor/scene-demo --lib
cargo test --locked -p eui --lib widgets::tree::tests
cargo build --locked -p cell_editor --features scene-demo --bin cell_editor_desktop
cargo check --locked -p cell_editor -p cell_scene_workbench --features cell_editor/scene-demo --target wasm32-unknown-unknown
```

本批无第三方依赖或锁文件变化。格式、文档和依赖政策检查由最终门禁记录确认。

## 实际运行与缺陷证据

Mac 初版实际显示两个双色立方体。进入导入目录，确认两个 Cube 分别为 Model 和 Prefab，
选中 Model 后真实拖动 Prefab，没有创建实例；独立审查定位到导航替换模型后遗漏目标缓存失效。
同一路径的[修复前失败](navigation-before.txt)与[修复后通过](navigation-after.txt)保留，
最终 8 项应用回归也覆盖该路径。

[Resize 原始现象](resize-before.txt)显示释放同帧扩大窗口时旧目标矩形不能接受新增范围；
最终合同明确改为布局变化取消旧手势，重叠区也不能继续落下，稳定后新手势成功。
[Tree 取消前失败](tree-cancel-before.txt)证明取消后可能产生一次 Select；共享取消修复后，
真实 Escape/程序取消、同一行继续移动和释放，以及下一次新点击回归通过。

初版独立窗口已正常关闭，修复后的二进制首次重开时遇 Mac 锁屏；用户继续后已完成实际复验：
进入导入目录，选中 Model 后拖动另一项 Prefab，只新增一个原点实例；一次 Undo 恢复两个，
Redo 恢复三个。新实例 Y 输入为 2.5，画面同步移动；适应场景后左键旋转正常，保存显示已保存。
随后完全关闭该写会话、重启并打开 Main.scene，仍显示三个实例、已保存状态，坐标 `[0,2.5,0]`
保持不变。[保存的作者文档](native-saved-scene.json)和[运行记录](runtime.json)记录身份与摘要。

原生 Open Project 对话框已打开此前工程；GLB 对话框选择固定双色夹具后生成第二个独立导入目录，
没有自动增加 Scene 实例。实际缩小窗口后工具栏换行，保存仍位于编辑区域内。右键平移尚未实际
验证；当前原生拖动工具只支持主键。验收窗口保留供查看，其它试用窗口未作关闭或修改。

Web 页面导航此前因无法核验管理员安全策略而被拒，本批未重试或绕过；仅完成 wasm 编译，
不能记为页面首帧或拖放交互通过。Windows 未运行。稳定材质绑定、精确鼠标落点和 D3/PBR
不属于本批已完成能力，D2 整体退出条件仍未满足。
