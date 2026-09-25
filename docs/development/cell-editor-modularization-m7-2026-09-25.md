# M7 总体验记录（进行中）

外观仍以[当前程序 M0 实跑截图](cell-editor-modularization-m0-baseline-2026-09-25.md)
为基准，不使用旧设计图。M6 对照图和实现见
[Inspector 阶段记录](cell-editor-modularization-m6-2026-09-25.md)。

## Web 实际操作

在 Apple M4 上以 `trunk build` 的静态产物、`http://127.0.0.1:8080/` 和浏览器
实际指针操作创建隔离项目 `Cell M7 QA 2026-09-25`：

- UI：创建 Button、将 OverlayPanel Slot 的水平对齐从左改为中；同一帧右栏高亮和
  画布位置更新，保存、关闭 Tab、重开后仍为中。
- Scene：创建 Entity，以三轴 `InputNumber` 把位置 X 步进到 0.1；保存、关闭 Tab、
  重开后仍显示 0.1。
- Blueprint：创建布尔节点，右栏直接单击把值从 `true` 改为 `false`，节点值同步
  回显。最初保存失败：`CommitWorkingCopy` 在 prepare 时强制编译不完整图，返回
  `NoExecutableNode`。修复后工具栏保存清除“未保存”标记；页面重载、重开项目后
  值仍为 `false`，状态仍为已保存。运行编译仍可单独报告该图不可执行。
- 图片：导入项目内 2×2 测试 PNG，双击打开预览；原始尺寸 100%、放大 125%、
  右旋 90°，切换 Blueprint Tab 再切回，视图状态未被重置。

早期构建启动时控制台偶有 `submitted frame count exceeded`。并行 GPU 用例揭示
同一帧的 25 张图片逐张消耗在途帧槽；现在把 raster 队列写入统一放在一次带
资源 pin 的提交中。已注册完成回调的 Web 帧槽回压按正常延期处理，未注册
恢复的真正错误仍保留错误提示。最新静态 Web 构建启动、打开项目和显示图片
缩略图时，控制台没有新的 error/warn；首帧后续重试机制仍需真实窗口长尾观测。

## 同机成对性能

使用 M0 提交 `d0deb5a6` 与最终代码 `e6aa4236` 各自编译出的测试二进制，在同一
Apple M4/Metal、debug smoke、200 节点和 199 条连接、每场景 12 帧预热与 60 帧
采样下交错执行五对。[十份原始报告](evidence/cell-editor-modularization-m7/)包含
每帧计时与资源/网格计数。以下是各对相对变化的中位数；负值为缩短：

| 场景 | CPU 帧 P95 | CPU 帧 P99 | 输入至 GPU 完成 P95 | 输入至 GPU 完成 P99 |
| --- | ---: | ---: | ---: | ---: |
| 适应视图 | +0.0% | -11.4% | -1.5% | -1.9% |
| 1:1 局部 | -0.9% | -1.8% | +0.9% | -1.7% |
| 鼠标拖动 | +0.6% | -1.7% | +0.0% | -3.7% |

几何缓存命中/重建和最大顶点数在十次鼠标拖动报告里相同；两版鼠标拖动的
五轮 60 帧样本均无 CPU 帧超过 10 ms。各轮长尾仍有设备调度波动，
配对中位数没有显示持续回退。
这一组是离屏 GPU 完成时间，包含设备调度波动，不包含窗口合成、真实项目
属性提交或 UI/Scene 端到端回显，不能据此宣布 M7 响应门禁全部通过。

以只读 Session 打开用户的 `/Volumes/App/Cell Projects/Petrol_Engine.cell`，对
`Main.scene` 连续两次构建 `Edit Fast` CPU 资源快照，保持同一
`ResourceCache`：[原始运行日志](evidence/cell-editor-modularization-m7/real-scene-cache.txt)。
第一次约 1.33 秒，第二次约 0.56 秒；264 个绘制图元保持相同，约 11.08 MB
payload 第二次读取量为零、缓存累计命中 557 项，保留约 25.48 MB 缓存资源。
描述符授权两次都重新检查约 3.85 MB，这是授权边界而非资源重新解码。
该探针不调用 GPU、不模拟 Tab 切换，也没有改动用户项目。

`cargo test --locked -p cell_project --features memory-first-authoring --test session_edit`
两项通过，证明试验性会话的接受编辑、恢复与发布边界在无窗口核心层可用；
正式 `cell_editor` 尚未启用该 feature，不能将此结果当成三编辑器的默认保存路径验收。

全 workspace 门禁揭示两个独立问题：InputNumber 默认小数精度已经改为一位，
原选择测试仍假定两位；该测试现显式固定两位精度并在后续默认精度断言前恢复，
10 项集成用例通过。`Affine3d::try_inverse` 把逆矩阵余子式行误作列存储，
旋转加非均匀缩放时求逆错误；改为列主序转置后，math 83 项、
`cell_3d` 53 项、`render` 125 项和 `scene_view` 35 项库测试通过，
Web 目标编译通过。
随后全目标门禁的并行 24 张缩略图用例暴露 UI raster 逐张提交帧槽耗尽；
改为同帧批量提交后，`render --test image_raster` 四项并行 Metal 测试、
`render --lib` 125 项以及 `eui_winit --lib` 28 项通过，Web 构建与浏览器
启动/项目缩略图复验通过。批量命中现有 raster 缓存时不额外提交空 GPU 帧。
随后 WGSL 校验用例暴露测试组装遗漏：生产 Scene shader 会附加阴影采样或
无阴影 stub，旧测试只拼主片段。运行时与测试现在共用一个组装函数，Metal 后端
对两种变体均通过；`render --lib` 125 项及 wasm 编译再次通过。
共享 UI 图集测试原先连续准备两个 GPU consumer，再开始第一次 readback；默认 8 个
在途帧槽会让第二个 consumer 的上传/呈现被正常回压，旧测试却把黑色输出当作
图集回归。测试现先结束初始上传，随后每个 consumer 分别准备、呈现、回读和
退休帧，再比较两份像素；不提高设备预算。`render --test shared_ui_atlas` 通过。

最终在干净提交上运行 `cargo test --locked --workspace --all-targets --quiet`：
179 个测试目标合计 2,911 项通过、54 项显式忽略，退出码 0；
[完整原始日志](evidence/cell-editor-modularization-m7/workspace-all-targets.txt)
包含所有测试目标及性能 target 的结果。

## Native 与未关闭门禁

`cargo build --locked -p cell_editor --bin cell_editor_desktop` 通过；以只读模式启动
`/Volumes/App/Cell Projects/Petrol_Engine.cell` 进程，没有启动日志错误。macOS
当前处于锁定状态，计算机操作接口无法读取原生窗口，因而真实窗口画面、输入、
动画和保存交互尚未验证。没有对该用户项目写入。

GPU/缩略图资源冷/热压力、异常退出和恢复、保存中继续编辑、外改与多 Tab 冲突、真实窗口
输入到回显 P95/P99，以及计划中未完成的 Host 收薄/动态 Inspector 声明式字段
仍需继续；在这些门禁关闭前不把新的会话/持久行为切为默认，也不宣称全阶段完成。
