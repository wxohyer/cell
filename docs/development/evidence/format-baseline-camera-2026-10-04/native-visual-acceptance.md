# Native 窗口与 Q/E 验收

日期：2026-10-04；实现提交 `b56b9398`。使用正式打包的 `Cell Editor.app`，通过原生窗口
创建项目、创建场景及组件、Inspector 编辑、保存、预览和冷启动重开。作品没有由脚本生成。
QA 项目位于 `target/qa/format-baseline-final/NativeCameraQA-2026-10-04.cell`（不提交）。

## 运行与窗口

[构建日志](qe-native-package.log)与[生成物身份](native-qe-build.json)记录原始构建时间、
源码工作树 HEAD、dirty 状态及二进制哈希。工作树在 `171111e6` 上应用本轮两个源码文件，
与主分支 `b56b9398` 的文件逐字节一致；不把原始打包 HEAD 伪记成最终主分支提交。
修复后二进制 SHA-256 为 `3469234882099849d6a2799ae6bd7f4990188b0a23406c06162370e781f79c03`。

Native 工具访问本轮恢复。初次启动绑定仍可能超时，应用已启动后重新绑定同一个 QA 路径可用。
某些窗口截图曾只有上部图像、其余白色；通过窗口正式 zoom 操作取得完整画面后再做视觉验收，
不将这些不完整截图当成渲染缺陷或通过证据。

- 原生菜单创建项目与 Scene；右键 Mesh → Cube 创建方盒。
- 没有相机时，场景预览使用编辑视角并呈现模型：[无主相机预览](native-no-camera-preview.png)。
- 右键创建轨道相机，Inspector 设置位置 `(0,0,5)`、focus distance 5、指定主相机。
  拖动实际改变预览视角：[拖动前](native-orbit-before.png)、[拖动后](native-orbit-after.png)。
- Inspector 替换为 PlanarMove，再替换为 Fly，正式保存；每次替换在同一 Entity 上产生新控制器身份。

## Q/E 缺陷与修复

旧输入层只向 Fly 发送 Q/E；Planar 求解器丢弃竖直分量，持续更新判断也忽略竖直输入。
修复两层后，PlanarMove WASD 保持在 world_up 的正交平面，Q 下移、E 上移沿 world_up；
Fly 保持局部 right/up/forward 移动。Orbit 不消费移动键。

[修复前 Input 回归](qe-input-before.log)明确失败；[修复前 math 回归](qe-math-before.log)也失败。
[修复后 Input](qe-input-after.log)2 项通过，[math lib](qe-math.log)95 项通过，
[实际保留式运行视口输入](qe-surface-tests.log)10 项通过，涵盖焦点、HUD、IME、取消、
按键 repeat、加速、指针最终增量与 owner 退休；[App wasm](qe-app-wasm.log)通过。
新增 math 覆盖旋转姿态、非 Y world_up、三轴归一、平滑释放、取消及 30/60Hz 一致性。

用户明确授权向本次 Native QA 窗口发送 WASD/QE CGEvent，每次保持 0.8 秒并自动松开。
辅助脚本验证 PID 对应指定 QA executable，finally 发送 key-up；其余电脑操作使用 cua_repl。
[按键日志](native-held-key-events.log)记录旧进程 12462 和修复后进程 17671。
CGEvent 使用 Apple 的[键盘事件接口](https://developer.apple.com/documentation/coregraphics/cgevent/init(keyboardeventsource:virtualkey:keydown:))。

旧包按住 Q 时模型没有位置变化：[基准](native-planar-q-before-fix-baseline.png)、
[按 Q 后](native-planar-q-before-fix.png)。两图差异只落在鼠标指针区域。
修复后每种控制器按 Q/E/W/S/A/D 并逐项观察截图：

| 控制器 | 初始 | Q 下降 | E 上升 | W 前进 | S 后退 | A 左移 | D 右移 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| PlanarMove | [图](native-planar-fixed-before.png) | [图](native-planar-fixed-q.png) | [图](native-planar-fixed-e.png) | [图](native-planar-fixed-w.png) | [图](native-planar-fixed-s.png) | [图](native-planar-fixed-a.png) | [图](native-planar-fixed-d.png) |
| Fly | [图](native-fly-fixed-before.png) | [图](native-fly-fixed-q.png) | [图](native-fly-fixed-e.png) | [图](native-fly-fixed-w.png) | [图](native-fly-fixed-s.png) | [图](native-fly-fixed-a.png) | [图](native-fly-fixed-d.png) |

[像素观察](native-navigation-observations.json)使用固定 ROI `[100,90,2780,1700]` 内模型浅灰像素，
排除 toolbar、指针与窗口圆角。Planar 的 Q 使模型顶边从 y560 移至 y262，E 恢复至 y560；
Fly 的 Q 从 y560 移至 y267，E 恢复至 y563。W 放大模型，S 缩回；A 向右移模型，D 恢复。
截图是运行画面证据，不据此宣称精确位移或所有系统设备均通过。

Fly 暂停后按 Q 再恢复，模型边界保持 `[1251,562,1626,1313]`：
[暂停](native-fly-paused.png)、[暂停时 Q](native-fly-paused-q.png)、[恢复](native-fly-resumed.png)。

## 作者边界、粘贴与重开

Planar 与 Fly 预览前后分别比较 Scene 原始字节 SHA-256，均一致，数值见像素观察 JSON。
停止后保存按钮禁用，编辑相机仍为原始 `(0,0,5)`；
[Planar 停止 AX](native-planar-stopped-ax.txt)、[Fly 停止 AX](native-fly-stopped-ax.txt)。
运行导航、暂停及恢复未写作者正文。

Native Inspector 实际点击字段、Cmd+A、粘贴、Enter：Planar 与 Fly 移动速度分别从 3/5 改为 1。
Cube 长度连续从 1 改为 3，保存，再改为 1，保存；每次确认都更新属性和模型。
[最终粘贴编辑](native-mesh-paste-final.png)。这补齐 Native 真粘贴证据；保留式完整 Input 的
连续异步粘贴回归仍保留。先前 Web 工具 paste 的焦点/确认差异保留在 Web 记录中，
未添加产品端绕过代码，未冒称本轮再次通过 Web 长按或 Web 工具 paste。

通过应用菜单正常退出，再冷启动相同 QA 包，打开相同项目并双击 Scene。
[Cube 重开](native-mesh-reopened.png)保留长度1、宽度2、高度2；
[Fly 重开](native-fly-reopened.png)保留主相机、启用状态、速度1、world_up 与平滑配置。
读取实际 Scene 验证 `cell-baseline-1` / `cell.scene` / version1，两个 Entity 和稳定 ID 保持；
Camera 控制器为 Fly，运行移动状态没有序列化。

本轮完成此前缺失的 Native 创建、Inspector、控制器运行、持续键盘移动、粘贴确认、
保存与正常退出重开验收。Mac Native 与 wasm 构建、既有 Chrome 合同及 Web 可视记录分别记账，
Windows/Linux 的实际窗口未在本台 macOS 上验收。
